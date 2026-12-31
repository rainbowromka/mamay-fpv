use std::sync::Arc;

use super::*;
use crate::terrain::{TerrainMesh, is_valid_surface_step};

impl App {
    /// Построить/перестроить сетку поверхности по текущему шагу со всеми текущими
    /// структурными линиями (они становятся встроенными и блокируются). Активный
    /// черновик, продолжение, выделение и растровые режимы сбрасываются до шага
    /// истории. Успех — ровно один шаг истории; ошибка не меняет документ.
    pub(super) fn build_terrain_surface(&mut self) -> PanelReply {
        self.rollback_active_raster_drag();
        self.raster_edit = None;
        self.cancel_active_baseline_placement();
        self.rollback_active_baseline_drag();
        self.scene.baseline_mode_enabled = false;
        self.rollback_group_move_drag();
        self.scene.group_move_enabled = false;
        self.group_scale = None;
        self.selected_layer = None;
        self.selection_state = None;
        self.cancel_structural_draft_internal();
        self.cancel_structural_line_selection_internal();
        self.structural_line_continuation = None;
        self.history.cancel_gesture();
        self.reset_cursor_default();

        let mesh = TerrainMesh::build(
            self.scene.half_extent,
            self.scene.surface_grid_step,
            &self.scene.structural_lines,
        )
        .map_err(|error| PanelError::TerrainBuild(error.to_string()))?;

        let before = self.scene.clone();
        self.scene.terrain = Some(Arc::new(mesh));
        self.scene.embedded_line_indices = (0..self.scene.structural_lines.len()).collect();
        self.history.push(before);
        self.sync_terrain_to_gpu();
        Ok(self.snapshot())
    }

    /// Задать шаг построения сетки (20…500 м). Сетка сама не перестраивается,
    /// настройка не создаёт шаг истории. Невалидный шаг отклоняется ошибкой.
    pub(super) fn set_surface_grid_step(&mut self, step: f32) -> PanelReply {
        if !is_valid_surface_step(step) {
            return Err(PanelError::InvalidSurfaceGridStep);
        }
        self.scene.set_surface_grid_step(step);
        self.sync_terrain_to_gpu();
        Ok(self.snapshot())
    }

    /// Галочка «Сетка» (каркас рёбер поверх растров); последняя из пары с «Поверхностью»
    /// не снимается (no-op, возвращающий текущий снимок).
    pub(super) fn set_wireframe_visible(&mut self, visible: bool) -> PanelReply {
        self.scene.set_surface_wireframe_visible(visible);
        self.sync_terrain_to_gpu();
        Ok(self.snapshot())
    }

    /// Галочка «Поверхность» (заливка поверхности); последняя из пары не снимается.
    pub(super) fn set_surface_fill_visible(&mut self, visible: bool) -> PanelReply {
        self.scene.set_surface_fill_visible(visible);
        self.sync_terrain_to_gpu();
        Ok(self.snapshot())
    }

    /// Галочка «Поверх растров» — порядок наложения заливки относительно растров.
    pub(super) fn set_surface_above_rasters(&mut self, above: bool) -> PanelReply {
        self.scene.surface_above_rasters = above;
        self.sync_terrain_to_gpu();
        Ok(self.snapshot())
    }

    /// Непрозрачность белой заливки поверхности (0…1, clamp).
    pub(super) fn set_surface_opacity(&mut self, opacity: f32) -> PanelReply {
        if opacity.is_finite() {
            self.scene.surface_opacity = opacity.clamp(0.0, 1.0);
        }
        self.sync_terrain_to_gpu();
        Ok(self.snapshot())
    }

    /// Синхронизирует GPU-ресурсы поверхности с документом: заливает вершины,
    /// индексы и рёбра каркаса только при смене сетки (сравнение `Arc` по
    /// указателю), а флаги отображения и непрозрачность — каждый вызов.
    pub(super) fn sync_terrain_to_gpu(&mut self) {
        let current: Option<Arc<TerrainMesh>> = self.scene.terrain.clone();
        let needs_upload = match (&self.uploaded_terrain, &current) {
            (Some(Some(prev)), Some(curr)) => !Arc::ptr_eq(prev, curr),
            (Some(None), None) | (None, None) => false,
            _ => true,
        };
        if let Some(renderer) = &mut self.renderer {
            if needs_upload {
                match &current {
                    Some(mesh) => {
                        let wire = mesh.wireframe_vertices();
                        renderer.set_terrain_geometry(&mesh.vertices, &mesh.indices, &wire);
                    }
                    None => {
                        let quad_vertices = self.scene.surface_vertices();
                        let quad_indices: Vec<u32> = SceneDocument::SURFACE_INDICES
                            .iter()
                            .map(|&i| u32::from(i))
                            .collect();
                        renderer.set_terrain_geometry(&quad_vertices, &quad_indices, &[]);
                    }
                }
                self.uploaded_terrain = Some(current);
            }
            renderer.set_surface_display(
                self.scene.show_surface,
                self.scene.show_wireframe,
                self.scene.surface_above_rasters,
                self.scene.surface_opacity,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structural_lines::{
        InsertKeyAction, StructuralLine, StructuralLineHit, DEFAULT_STRUCTURAL_LINE_COLOR,
    };

    fn test_line(x0: f32, y0: f32, x1: f32, y1: f32) -> StructuralLine {
        StructuralLine {
            points: vec![
                glam::Vec2::new(x0, y0),
                glam::Vec2::new((x0 + x1) * 0.5, (y0 + y1) * 0.5 + 30.0),
                glam::Vec2::new(x1, y1),
            ],
            color: DEFAULT_STRUCTURAL_LINE_COLOR,
        }
    }

    fn run_panel(
        app: &mut App,
        build: impl FnOnce(std::sync::mpsc::Sender<PanelReply>) -> EngineCommand,
    ) -> PanelReply {
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_panel_command(build(tx));
        rx.recv().expect("ответ команды панели")
    }

    #[test]
    fn build_embeds_lines_and_undo_redo_restores_mesh_and_locks_in_one_step() {
        let mut app = App::default();
        app.scene.structural_lines.push(test_line(-500.0, -200.0, 600.0, 400.0));
        app.scene.structural_lines.push(test_line(-100.0, 700.0, 200.0, -600.0));
        let can_undo_before = app.history.can_undo();

        let snap = run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply })
            .expect("построение поверхности");
        assert!(snap.surface_built && !snap.surface_dirty);
        assert!(snap.surface_vertex_count > 0 && snap.surface_triangle_count > 0);
        assert!(snap.can_undo && !can_undo_before);
        assert!(app.scene.is_structural_line_embedded(0) && app.scene.is_structural_line_embedded(1));
        if let Some(mesh) = &app.scene.terrain {
            assert!(mesh.validate(app.scene.half_extent, &app.scene.structural_lines).is_empty());
        }

        let snap = run_panel(&mut app, |reply| EngineCommand::Undo { reply }).expect("undo построения");
        assert!(!snap.surface_built, "один undo сразу снимает построенную сетку");
        assert!(snap.surface_vertex_count == 0 && snap.surface_triangle_count == 0);
        assert!(snap.can_redo);
        assert!(!app.scene.is_structural_line_embedded(0));

        let snap = run_panel(&mut app, |reply| EngineCommand::Redo { reply }).expect("redo построения");
        assert!(snap.surface_built && app.scene.is_structural_line_embedded(0));
    }

    #[test]
    fn embedded_line_is_selectable_but_not_editable_by_mouse_keys_or_panel() {
        let mut app = App::default();
        app.scene.structural_lines.push(test_line(-500.0, -200.0, 600.0, 400.0));
        app.scene.structural_lines[0].points.push(glam::Vec2::new(700.0, 500.0));
        run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply }).unwrap();

        let original_points = app.scene.structural_lines[0].points.clone();
        let original_color = app.scene.structural_lines[0].color;
        let hit = StructuralLineHit::Vertex { line: 0, point: 1 };
        let consumed = app.handle_structural_line_press_hit(Some(hit), original_points.get(1).copied());
        assert!(consumed, "клик по встроенной линии выделяет её и поглощается");
        assert_eq!(app.selected_structural_line, Some(0));
        assert!(app.structural_line_drag.is_none(), "перетаскивание не стартует");
        assert!(!app.update_structural_line_drag(Some(glam::Vec2::new(999.0, 999.0))));

        // Клик по сегменту встроенной линии тоже не запускает перетаскивание линии.
        let seg_hit = StructuralLineHit::Segment { line: 0, segment: 0 };
        assert!(app.handle_structural_line_press_hit(Some(seg_hit), Some(glam::Vec2::new(0.0, 0.0))));
        assert!(app.structural_line_drag.is_none());

        assert!(app.handle_structural_line_selection_key(KeyCode::Insert, false));
        assert!(!app.apply_insert_action(Some(InsertKeyAction::InsertVertex {
            segment: 0,
            point: glam::Vec2::new(10.0, 10.0),
        })));
        assert!(!app.apply_insert_action(Some(InsertKeyAction::StartContinuation { from_start: true })));
        assert!(app.structural_line_continuation.is_none());
        run_panel(&mut app, |reply| EngineCommand::StartStructuralLineContinuation {
            from_start: false,
            reply,
        }).unwrap();
        assert!(app.structural_line_continuation.is_none());

        run_panel(&mut app, |reply| EngineCommand::DeleteSelectedStructuralVertex { reply }).unwrap();
        assert!(app.handle_structural_line_selection_key(KeyCode::Delete, false));
        run_panel(&mut app, |reply| EngineCommand::DeleteSelectedStructuralLine { reply }).unwrap();
        assert_eq!(app.scene.structural_lines[0].points, original_points);
        assert_eq!(app.scene.structural_lines[0].color, original_color);
        assert_eq!(app.selected_structural_line, Some(0), "выделение не сброшено попыткой удаления");

        run_panel(&mut app, |reply| EngineCommand::SetSelectedStructuralLineColor {
            color: "#ff0000".to_owned(),
            reply,
        }).unwrap();
        assert_eq!(app.scene.structural_lines[0].color, original_color);

        let dto = app.selected_structural_line_dto().expect("выделенная линия в снимке");
        assert!(dto.embedded && !dto.can_delete_vertex);
        assert_eq!(app.scene.structural_lines.len(), 1);

        // Все заблокированные попытки не оставили шагов истории: следующий undo отменяет построение.
        assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
        assert_eq!(app.selected_structural_line, None, "Esc снимает выделение встроенной линии");
        run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        assert!(app.scene.terrain.is_none(), "верхний шаг истории — построение сетки");
    }

    #[test]
    fn new_line_after_build_edits_freely_and_becomes_locked_after_rebuild() {
        let mut app = App::default();
        app.scene.structural_lines.push(test_line(-500.0, -200.0, 600.0, 400.0));
        run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply }).unwrap();

        app.scene.structural_lines.push(test_line(-300.0, 800.0, 900.0, -700.0));
        assert!(!app.scene.is_structural_line_embedded(1));
        assert!(app.scene.is_surface_dirty(), "новая линия помечает построенную сетку устаревшей");

        let hit = StructuralLineHit::Vertex { line: 1, point: 0 };
        app.handle_structural_line_press_hit(Some(hit), Some(app.scene.structural_lines[1].points[0]));
        assert!(app.structural_line_drag.is_some());
        let before = app.scene.structural_lines[1].points[0];
        assert!(app.update_structural_line_drag(Some(before + glam::Vec2::new(50.0, -20.0))));
        assert!(app.end_structural_line_drag());
        assert_ne!(app.scene.structural_lines[1].points[0], before);

        run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply }).unwrap();
        assert!(app.scene.is_structural_line_embedded(1));
        assert!(!app.scene.is_surface_dirty());
    }

    #[test]
    fn deleting_nonembedded_line_keeps_mesh_and_undo_restores_consistently() {
        let mut app = App::default();
        app.scene.structural_lines.push(test_line(-500.0, -200.0, 600.0, 400.0));
        run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply }).unwrap();
        let original_arc = app.scene.terrain.clone().unwrap();

        let extra = test_line(-300.0, 800.0, 900.0, -700.0);
        app.scene.structural_lines.push(extra.clone());
        assert!(app.handle_structural_line_press_hit(
            Some(StructuralLineHit::Segment { line: 1, segment: 0 }),
            Some(glam::Vec2::new(0.0, 0.0)),
        ));
        run_panel(&mut app, |reply| EngineCommand::DeleteSelectedStructuralLine { reply }).unwrap();

        assert_eq!(app.scene.structural_lines.len(), 1);
        assert!(app.scene.is_structural_line_embedded(0), "встроенная линия осталась привязанной");
        assert!(Arc::ptr_eq(&original_arc, app.scene.terrain.as_ref().unwrap()), "сетка не перестраивалась");
        assert!(!app.scene.is_surface_dirty(), "оставшиеся линии совпадают с исходными — сетка снова актуальна");

        run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        assert_eq!(app.scene.structural_lines.len(), 2);
        assert_eq!(app.scene.structural_lines[1], extra);
        assert!(app.scene.is_structural_line_embedded(0));
        assert!(app.scene.is_surface_dirty(), "возврат лишней линии снова делает сетку устаревшей");
    }

    #[test]
    fn step_validation_visibility_invariant_and_surface_display_settings() {
        let mut app = App::default();
        assert_eq!(app.scene.surface_grid_step, 50.0);
        assert!(!app.scene.show_wireframe && app.scene.show_surface && !app.scene.surface_above_rasters);

        let snap = run_panel(&mut app, |reply| EngineCommand::SetSurfaceGridStep { step: 25.0, reply }).unwrap();
        assert_eq!(snap.surface_grid_step, 25.0);
        assert!(!snap.can_undo && !snap.surface_built, "смена шага не строит сетку и не пишет историю");
        for bad in [0.0, -5.0, 10.0, 501.0, f32::NAN] {
            let err = run_panel(&mut app, |reply| EngineCommand::SetSurfaceGridStep { step: bad, reply })
                .expect_err("невалидный шаг отклонён");
            assert_eq!(err, PanelError::InvalidSurfaceGridStep);
        }
        assert_eq!(app.scene.surface_grid_step, 25.0);

        let snap = run_panel(&mut app, |reply| EngineCommand::SetSurfaceAboveRasters { above: true, reply }).unwrap();
        assert!(snap.surface_above_rasters);
        let snap = run_panel(&mut app, |reply| EngineCommand::SetSurfaceOpacity { opacity: 0.35, reply }).unwrap();
        assert_eq!(snap.surface_opacity, 0.35);
        let snap = run_panel(&mut app, |reply| EngineCommand::SetSurfaceOpacity { opacity: 4.0, reply }).unwrap();
        assert_eq!(snap.surface_opacity, 1.0);

        run_panel(&mut app, |reply| EngineCommand::SetTerrainWireframeVisible { visible: true, reply }).unwrap();
        let snap = run_panel(&mut app, |reply| EngineCommand::SetSurfaceVisible { visible: false, reply }).unwrap();
        assert!(!snap.show_surface && snap.show_wireframe);
        let snap = run_panel(&mut app, |reply| EngineCommand::SetTerrainWireframeVisible { visible: false, reply }).unwrap();
        assert!(snap.show_wireframe, "последний каркас не снимается");
    }

    #[test]
    fn build_resets_draft_and_continuation_and_json_roundtrip_drops_mesh() {
        let mut app = App::default();
        app.scene.structural_lines.push(test_line(-500.0, -200.0, 600.0, 400.0));
        run_panel(&mut app, |reply| EngineCommand::StartStructuralLine { reply }).unwrap();
        assert!(app.structural_line_draft.is_some());
        run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply }).unwrap();
        assert!(app.structural_line_draft.is_none(), "построение сбрасывает незавершённый черновик");

        // Новая невстроенная линия — выделяем и запускаем продолжение, затем перестраиваем.
        app.scene.structural_lines.push(test_line(-300.0, 800.0, 900.0, -700.0));
        app.handle_structural_line_press_hit(
            Some(StructuralLineHit::Segment { line: 1, segment: 0 }),
            Some(glam::Vec2::new(0.0, 0.0)),
        );
        run_panel(&mut app, |reply| EngineCommand::StartStructuralLineContinuation {
            from_start: true,
            reply,
        }).unwrap();
        assert!(app.structural_line_continuation.is_some());
        run_panel(&mut app, |reply| EngineCommand::BuildTerrainSurface { reply }).unwrap();
        assert!(app.structural_line_continuation.is_none() && app.selected_structural_line.is_none());
        assert!(app.scene.is_structural_line_embedded(1));

        // JSON сцены не содержит сетки; после загрузки сетки нет и линии разблокированы.
        let dir = std::env::temp_dir().join(format!(
            "mamay_terrain_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scene.json");
        app.save_scene_to_path(&path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("\"terrain\"") && !raw.contains("surface_grid_step"));

        assert!(app.scene.terrain.is_some());
        app.load_scene_from_path(&path).expect("загрузка сохранённого JSON");
        assert!(app.scene.terrain.is_none());
        assert!(!app.scene.is_structural_line_embedded(0));
        assert!(!app.scene.is_structural_line_embedded(1));
        assert_eq!(app.scene.structural_lines.len(), 2);

        std::fs::remove_dir_all(&dir).ok();
    }
}
