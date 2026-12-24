//! Режимы редактирования растрового слоя на сцене (перемещение, далее поворот).
//!
//! Логика режима и жеста перетаскивания вынесена из `App` (см. `docs/AI.md`,
//! раздел 7): здесь хранятся целевой слой, активный инструмент и смещение точки
//! захвата. `App` лишь переводит курсор в точку плоскости `Z = 0`, вызывает
//! методы этого модуля и обновляет GPU и панель.

use glam::Vec2;
use serde::Serialize;

use crate::scene::RasterLayer;

/// Вид инструмента редактирования растра. В JSON передаётся строкой
/// (`"move"`, в задаче 2.11 добавится `"rotate"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RasterEditKind {
    Move,
}

impl RasterEditKind {
    /// Разбор имени инструмента из команды панели; неизвестное имя — `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "move" => Some(Self::Move),
            _ => None,
        }
    }
}

/// Активный жест перетаскивания левой кнопкой внутри режима.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ActiveDrag {
    /// Смещение от точки плоскости под курсором до центра слоя в момент нажатия:
    /// центр всегда равен `точка_под_курсором + grab_offset`, поэтому точка
    /// захвата не «улетает» из-под курсора.
    Move { grab_offset: Vec2 },
}

/// Активный режим редактирования конкретного слоя документа.
#[derive(Clone, Debug, PartialEq)]
pub struct RasterEditState {
    pub kind: RasterEditKind,
    /// Индекс целевого слоя в `SceneDocument::raster_layers` (и на GPU).
    pub layer: usize,
    drag: Option<ActiveDrag>,
}

impl RasterEditState {
    pub fn new(kind: RasterEditKind, layer: usize) -> Self {
        Self { kind, layer, drag: None }
    }

    /// Начинает перетаскивание, только если точка плоскости XY попадает в
    /// текущий (повёрнутый) прямоугольник целевого слоя; клик мимо картинки
    /// захват не открывает. Возвращает `true`, если захват начался.
    pub fn begin_drag(&mut self, layer: &RasterLayer, point: Vec2) -> bool {
        self.drag = None;
        if !layer.contains_point(point) {
            return false;
        }
        self.drag = Some(ActiveDrag::Move { grab_offset: layer.center() - point });
        true
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Ведёт слой за точкой курсора в плоскости XY (`Z = 0`), сохраняя смещение
    /// точки захвата. Возвращает `true`, если положение слоя изменилось.
    pub fn update_drag(&mut self, layer: &mut RasterLayer, point: Vec2) -> bool {
        let Some(ActiveDrag::Move { grab_offset }) = self.drag else {
            return false;
        };
        let shift = (point + grab_offset) - layer.center();
        if shift == Vec2::ZERO {
            return false;
        }
        layer.translate(shift.x, shift.y);
        true
    }

    /// Сбрасывает текущее перетаскивание (отпускание кнопки, потеря фокуса),
    /// не выключая сам режим.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Учитывает удаление слоя из документа: возвращает `false`, если режим
    /// должен быть выключен (удалён целевой слой); иначе корректирует индекс
    /// целевого слоя и сбрасывает незавершённый жест.
    pub fn adjust_after_removal(&mut self, removed_index: usize) -> bool {
        self.drag = None;
        if self.layer == removed_index {
            return false;
        }
        if self.layer > removed_index {
            self.layer -= 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::SURFACE_Z;
    use std::path::Path;

    fn sample_layer() -> RasterLayer {
        let mut layer =
            RasterLayer::new("а".to_owned(), Path::new("a.png").to_path_buf(), 100, 50);
        layer.bounds = crate::scene::Rect::new(-50.0, -25.0, 50.0, 25.0);
        layer
    }

    #[test]
    fn kind_parses_from_panel_name_and_serializes_lowercase() {
        assert_eq!(RasterEditKind::from_name("move"), Some(RasterEditKind::Move));
        assert_eq!(RasterEditKind::from_name("scale"), None);
        assert_eq!(
            serde_json::to_value(RasterEditKind::Move).unwrap(),
            serde_json::json!("move")
        );
    }

    #[test]
    fn drag_requires_grab_on_image_and_keeps_grab_point_under_cursor() {
        let mut layer = sample_layer();
        let mut edit = RasterEditState::new(RasterEditKind::Move, 0);

        // Клик мимо картинки захват не начинает и слой не двигает.
        assert!(!edit.begin_drag(&layer, Vec2::new(60.0, 0.0)));
        assert!(!edit.is_dragging());
        assert!(!edit.update_drag(&mut layer, Vec2::new(200.0, 200.0)));
        assert_eq!(layer.center(), Vec2::ZERO);

        // Захват за угол (40, 20): смещение точки до центра = (40, 20).
        assert!(edit.begin_drag(&layer, Vec2::new(40.0, 20.0)));
        assert!(edit.is_dragging());
        assert!(edit.update_drag(&mut layer, Vec2::new(140.0, 50.0)));
        // Центр сдвинулся ровно на сдвиг точки курсора: (100, 30).
        assert!((layer.center() - Vec2::new(100.0, 30.0)).length() < 1e-4);
        assert_eq!(layer.bounds, crate::scene::Rect::new(50.0, 5.0, 150.0, 55.0));
        // Перенос сохраняет высоту Z = 0 у всех углов квада.
        for corner in layer.quad_corners() {
            assert_eq!(corner.z, SURFACE_Z);
        }

        // После отпускания кнопки движение мыши слой больше не сдвигает.
        edit.end_drag();
        assert!(!edit.is_dragging());
        assert!(!edit.update_drag(&mut layer, Vec2::new(0.0, 0.0)));
        assert!((layer.center() - Vec2::new(100.0, 30.0)).length() < 1e-4);
    }

    #[test]
    fn removal_resets_or_reindexes_target_layer() {
        let mut edit = RasterEditState::new(RasterEditKind::Move, 2);
        // Удаление слоя с меньшим индексом сдвигает цель с 2 на 1.
        assert!(edit.adjust_after_removal(0));
        assert_eq!(edit.layer, 1);
        // Удаление слоя с бо́льшим индексом индекс цели не меняет.
        assert!(edit.adjust_after_removal(2));
        assert_eq!(edit.layer, 1);
        // Удаление самого целевого слоя выключает режим.
        assert!(!edit.adjust_after_removal(1));

        // Удаление другого слоя сбрасывает и незавершённый жест.
        let layer = sample_layer();
        let mut edit = RasterEditState::new(RasterEditKind::Move, 3);
        assert!(edit.begin_drag(&layer, Vec2::ZERO));
        assert!(edit.adjust_after_removal(0));
        assert!(!edit.is_dragging());
    }
}
