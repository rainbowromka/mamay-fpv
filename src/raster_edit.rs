//! Режимы редактирования растрового слоя на сцене: перемещение, поворот и масштаб мышью.
//!
//! Логика режима и жеста перетаскивания вынесена из `App` (см. `docs/AI.md`,
//! раздел 7): здесь хранятся целевой слой, активный инструмент и параметры
//! жеста от момента нажатия кнопки. `App` лишь переводит курсор в точку
//! плоскости `Z = 0`, вызывает методы этого модуля и обновляет GPU и панель.

use glam::Vec2;
use serde::Serialize;

use crate::scene::RasterLayer;

/// Полный поворот за перетаскивание на всю высоту вьюпорта — 45° (π/4 рад).
pub const FULL_VIEWPORT_ROTATION_RADIANS: f32 = std::f32::consts::FRAC_PI_4;

/// Угловой сдвиг жеста поворота в радианах по вертикальному смещению курсора
/// в физических пикселях окна: полная высота вьюпорта = 45°. Движение вверх
/// (`cursor_y` уменьшается) даёт положительный угол (против часовой стрелки
/// при взгляде сверху), вниз — отрицательный (по часовой). Нулевая или
/// некорректная высота вьюпорта безопасно даёт нулевой сдвиг.
pub fn rotation_delta_radians(
    start_cursor_y: f32,
    current_cursor_y: f32,
    viewport_height: f32,
) -> f32 {
    if viewport_height <= 0.0 || !viewport_height.is_finite() {
        return 0.0;
    }
    ((start_cursor_y - current_cursor_y) / viewport_height) * FULL_VIEWPORT_ROTATION_RADIANS
}

/// Изменение масштаба за перетаскивание на всю высоту вьюпорта — 50% размера.
pub const FULL_VIEWPORT_SCALE_CHANGE: f32 = 0.5;

/// Минимальный полуразмер стороны слоя в метрах (сторона не меньше 1 м),
/// чтобы масштабирование не вырождало прямоугольник в ноль или отрицание.
pub const MIN_HALF_SIDE_METERS: f32 = 0.5;

/// Множитель масштаба к размеру на момент нажатия по вертикальному смещению
/// курсора: полная высота вьюпорта вверх — ×1.5 (+50%), вниз — ×0.5 (−50%).
/// Возврат курсора в точку нажатия даёт ровно 1.0. Некорректная высота
/// вьюпорта безопасно даёт 1.0.
pub fn scale_factor(
    start_cursor_y: f32,
    current_cursor_y: f32,
    viewport_height: f32,
) -> f32 {
    if viewport_height <= 0.0 || !viewport_height.is_finite() {
        return 1.0;
    }
    1.0 + ((start_cursor_y - current_cursor_y) / viewport_height) * FULL_VIEWPORT_SCALE_CHANGE
}

/// Вид инструмента редактирования растра. В JSON передаётся строкой
/// (`"move"`, `"rotate"`, `"scale"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RasterEditKind {
    Move,
    Rotate,
    Scale,
}

impl RasterEditKind {
    /// Разбор имени инструмента из команды панели; неизвестное имя — `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "move" => Some(Self::Move),
            "rotate" => Some(Self::Rotate),
            "scale" => Some(Self::Scale),
            _ => None,
        }
    }
}

/// Параметры момента нажатия левой кнопки: точка на плоскости `Z = 0` (для
/// проверки попадания в картинку и перемещения), экранная Y и высота вьюпорта.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragStart {
    pub point: Vec2,
    pub cursor_y: f32,
    pub viewport_height: f32,
}

/// Активный жест перетаскивания левой кнопкой внутри режима.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ActiveDrag {
    /// Смещение от точки плоскости под курсором до центра слоя в момент нажатия:
    /// центр всегда равен `точка_под_курсором + grab_offset`, поэтому точка
    /// захвата не «улетает» из-под курсора.
    Move { grab_offset: Vec2 },
    /// Угол и позиция курсора в момент нажатия: угол в любой момент жеста
    /// равен `start_rotation + delta(курсор)`, а не сумме мелких приращений —
    /// поэтому движение вверх-вниз и возврат курсора точно возвращают угол.
    Rotate { start_cursor_y: f32, start_rotation: f32, viewport_height: f32 },
    /// Полуразмеры и позиция курсора в момент нажатия: размер в любой момент
    /// жеста равен `start_half_size * factor(курсор)` с нижним ограничением,
    /// без накопления мелких погрешностей.
    Scale { start_cursor_y: f32, start_half_size: Vec2, viewport_height: f32 },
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
    /// захват не открывает ни в одном режиме. Возвращает `true`, если захват
    /// начался.
    pub fn begin_drag(&mut self, layer: &RasterLayer, start: DragStart) -> bool {
        self.drag = None;
        if !layer.contains_point(start.point) {
            return false;
        }
        self.drag = Some(match self.kind {
            RasterEditKind::Move => ActiveDrag::Move { grab_offset: layer.center() - start.point },
            RasterEditKind::Rotate => ActiveDrag::Rotate {
                start_cursor_y: start.cursor_y,
                start_rotation: layer.rotation,
                viewport_height: start.viewport_height,
            },
            RasterEditKind::Scale => ActiveDrag::Scale {
                start_cursor_y: start.cursor_y,
                start_half_size: layer.half_size(),
                viewport_height: start.viewport_height,
            },
        });
        true
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Обновляет активный жест по текущему положению курсора. Для перемещения
    /// нужна точка плоскости XY `point` (перенос слоя строго по XY), для
    /// поворота и масштаба — только экранная `cursor_y`. Возвращает `true`,
    /// если слой изменился.
    pub fn update_drag(
        &mut self,
        layer: &mut RasterLayer,
        point: Option<Vec2>,
        cursor_y: f32,
    ) -> bool {
        match self.drag {
            Some(ActiveDrag::Move { grab_offset }) => {
                let Some(point) = point else {
                    return false;
                };
                let shift = (point + grab_offset) - layer.center();
                if shift == Vec2::ZERO {
                    return false;
                }
                layer.translate(shift.x, shift.y);
                true
            }
            Some(ActiveDrag::Rotate { start_cursor_y, start_rotation, viewport_height }) => {
                let next = start_rotation
                    + rotation_delta_radians(start_cursor_y, cursor_y, viewport_height);
                if (next - layer.rotation).abs() < 1e-7 {
                    return false;
                }
                layer.rotation = next;
                true
            }
            Some(ActiveDrag::Scale { start_cursor_y, start_half_size, viewport_height }) => {
                let factor = scale_factor(start_cursor_y, cursor_y, viewport_height);
                let half = start_half_size * factor;
                let next = Vec2::new(
                    half.x.max(MIN_HALF_SIDE_METERS),
                    half.y.max(MIN_HALF_SIDE_METERS),
                );
                if (next - layer.half_size()).length() < 1e-6 {
                    return false;
                }
                layer.set_half_size(next);
                true
            }
            None => false,
        }
    }

    /// Сбрасывает текущее перетаскивание без отката: отпускание кнопки мыши
    /// фиксирует достигнутое положение, угол или размер.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Отменяет незавершённый жест (например, по `Esc` или потере фокуса):
    /// поворот возвращает угол, масштаб — размер до нажатия кнопки мыши.
    /// Возвращает `true`, если активный жест был сброшен.
    pub fn rollback_drag(&mut self, layer: &mut RasterLayer) -> bool {
        match self.drag.take() {
            Some(ActiveDrag::Rotate { start_rotation, .. }) => {
                layer.rotation = start_rotation;
                true
            }
            Some(ActiveDrag::Scale { start_half_size, .. }) => {
                layer.set_half_size(start_half_size);
                true
            }
            Some(ActiveDrag::Move { .. }) => true,
            None => false,
        }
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

    /// Учитывает обмен местами слоёв `a` и `b` в документе: цель режима
    /// остаётся на том же самом слое с его новым индексом. Незавершённый жест
    /// вызывающий откатывает до перестановки.
    pub fn adjust_after_swap(&mut self, a: usize, b: usize) {
        if self.layer == a {
            self.layer = b;
        } else if self.layer == b {
            self.layer = a;
        }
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

    fn press(point: Vec2, cursor_y: f32) -> DragStart {
        DragStart { point, cursor_y, viewport_height: 800.0 }
    }

    #[test]
    fn kind_parses_from_panel_name_and_serializes_lowercase() {
        assert_eq!(RasterEditKind::from_name("move"), Some(RasterEditKind::Move));
        assert_eq!(RasterEditKind::from_name("rotate"), Some(RasterEditKind::Rotate));
        assert_eq!(RasterEditKind::from_name("scale"), Some(RasterEditKind::Scale));
        assert_eq!(RasterEditKind::from_name("unknown"), None);
        assert_eq!(
            serde_json::to_value(RasterEditKind::Move).unwrap(),
            serde_json::json!("move")
        );
        assert_eq!(
            serde_json::to_value(RasterEditKind::Rotate).unwrap(),
            serde_json::json!("rotate")
        );
        assert_eq!(
            serde_json::to_value(RasterEditKind::Scale).unwrap(),
            serde_json::json!("scale")
        );
    }

    #[test]
    fn drag_requires_grab_on_image_and_keeps_grab_point_under_cursor() {
        let mut layer = sample_layer();
        let mut edit = RasterEditState::new(RasterEditKind::Move, 0);

        // Клик мимо картинки захват не начинает и слой не двигает.
        assert!(!edit.begin_drag(&layer, press(Vec2::new(60.0, 0.0), 100.0)));
        assert!(!edit.is_dragging());
        assert!(!edit.update_drag(&mut layer, Some(Vec2::new(200.0, 200.0)), 0.0));
        assert_eq!(layer.center(), Vec2::ZERO);

        // Захват за угол (40, 20): смещение точки до центра = (40, 20).
        assert!(edit.begin_drag(&layer, press(Vec2::new(40.0, 20.0), 100.0)));
        assert!(edit.is_dragging());
        assert!(edit.update_drag(&mut layer, Some(Vec2::new(140.0, 50.0)), 50.0));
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
        assert!(!edit.update_drag(&mut layer, Some(Vec2::new(0.0, 0.0)), 0.0));
        assert!((layer.center() - Vec2::new(100.0, 30.0)).length() < 1e-4);
    }

    #[test]
    fn rotation_delta_math_full_height_direction_and_zero_viewport() {
        // Полная высота вьюпорта вверх — +45° (против часовой), вниз — -45°.
        let up = rotation_delta_radians(800.0, 0.0, 800.0);
        assert!((up - std::f32::consts::FRAC_PI_4).abs() < 1e-6, "вверх: {up}");
        let down = rotation_delta_radians(0.0, 800.0, 800.0);
        assert!((down + std::f32::consts::FRAC_PI_4).abs() < 1e-6, "вниз: {down}");
        // Половина высоты (сдвиг 400 из 800) — половина угла (22.5°).
        let half = rotation_delta_radians(800.0, 400.0, 800.0);
        assert!((half.to_degrees() - 22.5).abs() < 1e-3);
        // Возврат курсора в точку нажатия — нулевой угол, на любом экране.
        assert_eq!(rotation_delta_radians(123.0, 123.0, 900.0), 0.0);
        // Нулевая и отрицательная высота вьюпорта безопасны (без NaN/inf).
        assert_eq!(rotation_delta_radians(300.0, 0.0, 0.0), 0.0);
        assert_eq!(rotation_delta_radians(300.0, 0.0, -10.0), 0.0);
        assert_eq!(rotation_delta_radians(300.0, 0.0, f32::NAN), 0.0);
    }

    #[test]
    fn rotate_drag_accumulates_around_center_and_normalizes_display_angle() {
        let mut layer = sample_layer();
        layer.translate(120.0, -40.0);
        let initial_corners = layer.quad_corners();
        let mut edit = RasterEditState::new(RasterEditKind::Rotate, 0);

        // Клик мимо повёрнутой картинки не начинает поворот.
        assert!(!edit.begin_drag(&layer, press(Vec2::new(500.0, 500.0), 300.0)));
        assert!(!edit.is_dragging());

        // Жест 1: курсор на (120, -40) в плоскости (центр слоя), экран Y = 600.
        // Ведём вверх на 200 px из 800 (1/4 высоты) — поворот на +11.25°.
        assert!(edit.begin_drag(&layer, press(layer.center(), 600.0)));
        assert!(edit.update_drag(&mut layer, None, 400.0));
        assert!((layer.rotation - (std::f32::consts::FRAC_PI_4 * 0.25)).abs() < 1e-5);
        // Центр вращения не сдвигается, Z углов остаётся 0, размер сторон не меняется.
        assert!((layer.center() - Vec2::new(120.0, -40.0)).length() < 1e-4);
        for corner in layer.quad_corners() {
            assert_eq!(corner.z, SURFACE_Z);
        }
        let half = layer.half_size();
        let corners = layer.quad_corners();
        let rotated_dist = (corners[0] - corners[1]).length();
        assert!((rotated_dist - 2.0 * half.x).abs() < 1e-3, "ширина квада изменилась: {rotated_dist}");

        // Жест 2 (без выключения режима): ещё раз поворачиваем на +11.25° —
        // внутренний угол накапливается, а центр остаётся прежним.
        edit.end_drag();
        assert!(!edit.is_dragging());
        assert!(edit.begin_drag(&layer, press(layer.center(), 600.0)));
        assert!(edit.update_drag(&mut layer, None, 400.0));
        assert!((layer.rotation.to_degrees() - 22.5).abs() < 1e-3);
        assert!((layer.center() - Vec2::new(120.0, -40.0)).length() < 1e-4);
        assert_ne!(layer.quad_corners(), initial_corners);

        // Накопление без ограничения диапазона: несколько полных оборотов внутри,
        // отображаемый угол остаётся в 0…360°.
        edit.end_drag();
        layer.rotation = 0.0;
        for _ in 0..9 {
            assert!(edit.begin_drag(&layer, press(layer.center(), 800.0)));
            assert!(edit.update_drag(&mut layer, None, 0.0)); // +45° за жест
            edit.end_drag();
        }
        assert!((layer.rotation.to_degrees() - 405.0).abs() < 1e-3);
        assert!((layer.rotation_degrees() - 45.0).abs() < 1e-3);
    }

    #[test]
    fn rotate_rollback_restores_angle_and_release_fixes_it() {
        let mut layer = sample_layer();
        layer.rotation = 0.3;
        let mut edit = RasterEditState::new(RasterEditKind::Rotate, 0);

        // Жест отменяется (Esc/потеря фокуса): угол откатывается к 0.3.
        assert!(edit.begin_drag(&layer, press(Vec2::ZERO, 500.0)));
        assert!(edit.update_drag(&mut layer, None, 100.0));
        assert_ne!(layer.rotation, 0.3);
        assert!(edit.rollback_drag(&mut layer));
        assert!((layer.rotation - 0.3).abs() < 1e-6);
        assert!(!edit.is_dragging(), "после отката жест завершён");
        // Повторный откат без жеста ничего не делает.
        assert!(!edit.rollback_drag(&mut layer));

        // Отпускание кнопки фиксирует угол, и обычный end_drag не откатывает его.
        assert!(edit.begin_drag(&layer, press(Vec2::ZERO, 500.0)));
        assert!(edit.update_drag(&mut layer, None, 300.0));
        let committed = layer.rotation;
        edit.end_drag();
        assert_eq!(layer.rotation, committed);
        assert!(!edit.rollback_drag(&mut layer));
        assert!((layer.rotation - committed).abs() < 1e-7);
    }

    #[test]
    fn scale_factor_math_full_height_direction_and_zero_viewport() {
        assert!((scale_factor(800.0, 0.0, 800.0) - 1.5).abs() < 1e-6);
        assert!((scale_factor(0.0, 800.0, 800.0) - 0.5).abs() < 1e-6);
        assert!((scale_factor(800.0, 400.0, 800.0) - 1.25).abs() < 1e-6);
        assert_eq!(scale_factor(123.0, 123.0, 900.0), 1.0);
        assert_eq!(scale_factor(300.0, 0.0, 0.0), 1.0);
        assert_eq!(scale_factor(300.0, 0.0, -10.0), 1.0);
        assert_eq!(scale_factor(300.0, 0.0, f32::NAN), 1.0);
    }

    #[test]
    fn scale_drag_is_uniform_around_center_on_z0_with_min_clamp_and_rollback() {
        let mut layer = sample_layer();
        layer.bounds = crate::scene::Rect::new(120.0 - 40.0, -40.0 - 10.0, 120.0 + 40.0, -40.0 + 10.0);
        layer.rotation = 30f32.to_radians();
        let center = layer.center();
        let mut edit = RasterEditState::new(RasterEditKind::Scale, 0);

        // Клик мимо картинки не начинает масштабирование.
        assert!(!edit.begin_drag(&layer, press(Vec2::new(500.0, 500.0), 300.0)));

        // Сдвиг вверх на полвьюпорта (400 из 800) — +25% к размеру: 80×20 -> 100×25.
        assert!(edit.begin_drag(&layer, press(center, 600.0)));
        assert!(edit.update_drag(&mut layer, None, 200.0));
        let half = layer.half_size();
        assert!((half.x - 50.0).abs() < 1e-4 && (half.y - 12.5).abs() < 1e-4, "half: {half}");
        assert!((layer.center() - center).length() < 1e-4, "центр неподвижен");
        assert!((layer.rotation.to_degrees() - 30.0).abs() < 1e-4, "угол не меняется");
        for corner in layer.quad_corners() {
            assert_eq!(corner.z, SURFACE_Z);
        }

        // Возврат курсора в точку нажатия возвращает исходный размер точно.
        assert!(edit.update_drag(&mut layer, None, 600.0));
        assert!((layer.half_size() - Vec2::new(40.0, 10.0)).length() < 1e-5);

        // Сильное движение вниз упирается в минимальный размер, не вырождая слой.
        assert!(edit.update_drag(&mut layer, None, 5000.0));
        let min_half = layer.half_size();
        assert_eq!(min_half, Vec2::splat(MIN_HALF_SIDE_METERS));

        // Esc откатывает размер к размеру до нажатия (min_half после первого end_drag).
        edit.end_drag();
        assert!(edit.begin_drag(&layer, press(center, 600.0)));
        assert!(edit.update_drag(&mut layer, None, 200.0));
        assert!(edit.rollback_drag(&mut layer));
        assert!((layer.half_size() - min_half).length() < 1e-5);

        // Отпускание кнопки фиксирует новый размер.
        assert!(edit.begin_drag(&layer, press(center, 600.0)));
        assert!(edit.update_drag(&mut layer, None, 200.0));
        let committed = layer.half_size();
        edit.end_drag();
        assert_eq!(layer.half_size(), committed);
        assert!(!edit.rollback_drag(&mut layer));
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
        assert!(edit.begin_drag(&layer, press(Vec2::ZERO, 100.0)));
        assert!(edit.adjust_after_removal(0));
        assert!(!edit.is_dragging());
    }

    #[test]
    fn swap_follows_target_layer_without_touching_others() {
        let mut edit = RasterEditState::new(RasterEditKind::Rotate, 2);
        // Целевой слой меняется местами с соседом — цель идёт за ним.
        edit.adjust_after_swap(1, 2);
        assert_eq!(edit.layer, 1);
        // Перестановка двух других слоёв цель не сдвигает.
        edit.adjust_after_swap(0, 2);
        assert_eq!(edit.layer, 1);
        // Соседняя перестановка через другую пару снова переносит цель.
        edit.adjust_after_swap(0, 1);
        assert_eq!(edit.layer, 0);
        assert_eq!(edit.kind, RasterEditKind::Rotate);
    }
}
