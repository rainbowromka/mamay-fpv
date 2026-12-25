//! Жест общего режима привязки: захват квадратика A или B базисной линии и
//! масштабирование/поворот растра относительно неподвижной второй точки.
//!
//! Роли точек симметричны: какой квадратик схватили — та точка движется за
//! курсором, а вторая остаётся на своих мировых координатах. Координаты точек
//! в долях полуразмера (`rel`) не меняются вообще — меняются только центр,
//! полуразмеры и угол поворота слоя, поэтому линия жёстко привязана к картинке.
//!
//! Модуль не зависит от окна и GPU: `App` переводит курсор в экранные пиксели и
//! точку плоскости `SURFACE_Z`, а затем синхронизирует вершины квада на GPU.

use glam::Vec2;

use crate::baseline::{Baseline, world_from_rel};
use crate::raster_edit::MIN_HALF_SIDE_METERS;
use crate::scene::{RasterLayer, Rect};

/// Какой конец базисной линии захвачен мышью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaselinePoint {
    A,
    B,
}

impl BaselinePoint {
    fn rel(self, baseline: &Baseline) -> Vec2 {
        match self {
            Self::A => baseline.a,
            Self::B => baseline.b,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

/// Кандидат на захват при нажатии мыши: центр квадратика в экранных пикселях.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SquareHitCandidate {
    /// Индекс слоя в документе: больший индекс рисуется поверх и стоит выше
    /// в списке панели — он и побеждает при пересечении зон захвата.
    pub layer: usize,
    pub point: BaselinePoint,
    pub screen: (f32, f32),
}

/// Ищет квадратик под курсором внутри квадратной зоны `±hit_half_px` пикселей.
/// Из нескольких попаданий выбирает слой с большим индексом (выше на сцене),
/// при равном слое — ближайший к центру квадратика.
pub fn pick_square(
    candidates: &[SquareHitCandidate],
    cursor_screen: (f32, f32),
    hit_half_px: f32,
) -> Option<(usize, BaselinePoint)> {
    candidates
        .iter()
        .filter_map(|candidate| {
            let dx = cursor_screen.0 - candidate.screen.0;
            let dy = cursor_screen.1 - candidate.screen.1;
            if dx.abs() <= hit_half_px && dy.abs() <= hit_half_px {
                Some((candidate, dx * dx + dy * dy))
            } else {
                None
            }
        })
        .max_by(|(a, dist_a), (b, dist_b)| {
            a.layer
                .cmp(&b.layer)
                .then_with(|| dist_b.total_cmp(dist_a))
        })
        .map(|(candidate, _)| (candidate.layer, candidate.point))
}

fn rotate_vec(v: Vec2, angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

/// Меньший положительный угол между векторами `from` и `to` в `(-π, π]`:
/// переход через ±180° не даёт скачка на 360°.
fn angle_between(from: Vec2, to: Vec2) -> f32 {
    (to.y.atan2(to.x) - from.y.atan2(from.x) + std::f32::consts::PI)
        .rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI
}

/// Активное перетаскивание одного квадратика базисной линии в общем режиме
/// привязки. Сессия живёт от нажатия левой кнопки до отпускания (или отката
/// по `Esc`/потере фокуса).
pub struct BaselineDragSession {
    pub layer: usize,
    pub point: BaselinePoint,
    anchor_rel: Vec2,
    anchor_world: Vec2,
    start_half: Vec2,
    start_bounds: Rect,
    start_rotation: f32,
    v0: Vec2,
    v0_len: f32,
    min_length_world: f32,
    scale: bool,
    rotate: bool,
}

impl BaselineDragSession {
    /// Начинает жест за точку `point` слоя `layer_index`, если у слоя есть
    /// базисная линия и включён хотя бы один из флагов `baseline_scale` или
    /// `baseline_rotate`. `min_length_world` — минимальная длина линии в метрах
    /// (соответствует минимальной длине в экранных пикселях).
    pub fn begin(
        layer_index: usize,
        point: BaselinePoint,
        layer: &RasterLayer,
        min_length_world: f32,
    ) -> Option<Self> {
        let baseline = layer.baseline?;
        if !layer.baseline_scale && !layer.baseline_rotate {
            return None;
        }
        let anchor_point = point.other();
        let anchor_rel = anchor_point.rel(&baseline);
        let anchor_world = world_from_rel(layer, anchor_rel);
        let grabbed_world = world_from_rel(layer, point.rel(&baseline));
        let v0 = grabbed_world - anchor_world;
        let v0_len = v0.length();
        if !v0_len.is_finite() || v0_len < 1e-4 {
            return None;
        }
        Some(Self {
            layer: layer_index,
            point,
            anchor_rel,
            anchor_world,
            start_half: layer.half_size(),
            start_bounds: layer.bounds,
            start_rotation: layer.rotation,
            v0,
            v0_len,
            min_length_world: min_length_world.max(0.0),
            scale: layer.baseline_scale,
            rotate: layer.baseline_rotate,
        })
    }

    /// Мировые координаты неподвижной точки-якоря (не меняются весь жест).
    pub fn anchor_world(&self) -> Vec2 {
        self.anchor_world
    }

    /// Минимальный допустимый множитель размера относительно начала жеста:
    /// ограничивает и минимальный полуразмер стороны, и минимальную длину линии.
    fn min_scale(&self) -> f32 {
        let by_half = MIN_HALF_SIDE_METERS / self.start_half.x.min(self.start_half.y);
        let by_line = self.min_length_world / self.v0_len;
        by_half.max(by_line).max(1e-4)
    }

    /// Пересчитывает слой под текущую мировую точку курсора на плоскости.
    /// Возвращает `true`, если геометрия слоя изменилась. Якорная точка остаётся
    /// ровно на `anchor_world` при любой комбинации флагов.
    pub fn update(&mut self, layer: &mut RasterLayer, cursor_world: Option<Vec2>) -> bool {
        let Some(cursor) = cursor_world.filter(|p| p.is_finite()) else {
            return false;
        };
        if !self.scale && !self.rotate {
            return false;
        }
        let to_cursor = cursor - self.anchor_world;
        let dist = to_cursor.length();
        let min_scale = self.min_scale();

        let (scale_factor, delta_angle) = match (self.scale, self.rotate) {
            (true, false) => {
                let projected = to_cursor.dot(self.v0) / (self.v0_len * self.v0_len);
                (projected.max(min_scale), 0.0)
            }
            (false, true) => {
                let angle = if dist > 1e-4 {
                    angle_between(self.v0, to_cursor)
                } else {
                    0.0
                };
                (1.0, angle)
            }
            (true, true) => {
                let factor = if dist > 1e-4 { dist / self.v0_len } else { min_scale };
                let angle = if dist > 1e-4 {
                    angle_between(self.v0, to_cursor)
                } else {
                    0.0
                };
                (factor.max(min_scale), angle)
            }
            (false, false) => return false,
        };

        let new_half = (self.start_half * scale_factor).max(Vec2::splat(MIN_HALF_SIDE_METERS));
        let new_rotation = self.start_rotation + delta_angle;
        let new_center = self.anchor_world - rotate_vec(self.anchor_rel * new_half, new_rotation);

        let changed = (layer.bounds.min_x - (new_center.x - new_half.x)).abs() > 1e-5
            || (layer.bounds.min_y - (new_center.y - new_half.y)).abs() > 1e-5
            || (layer.bounds.max_x - (new_center.x + new_half.x)).abs() > 1e-5
            || (layer.bounds.max_y - (new_center.y + new_half.y)).abs() > 1e-5
            || (layer.rotation - new_rotation).abs() > 1e-7;
        if changed {
            layer.set_center_and_half_size(new_center, new_half);
            layer.rotation = new_rotation;
        }
        changed
    }

    /// Восстанавливает границы и угол слоя на момент нажатия кнопки мыши.
    pub fn rollback(&self, layer: &mut RasterLayer) {
        layer.bounds = self.start_bounds;
        layer.rotation = self.start_rotation;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::SURFACE_Z;
    use std::path::Path;

    fn layer_with_line(scale: bool, rotate: bool) -> RasterLayer {
        let mut layer = RasterLayer::new("а".to_owned(), Path::new("a.png").to_path_buf(), 200, 100);
        layer.bounds = Rect::new(-100.0, -50.0, 100.0, 50.0);
        layer.rotation = 20f32.to_radians();
        layer.baseline = Some(
            Baseline::from_world(&layer, Vec2::new(-40.0, -10.0), Vec2::new(50.0, 25.0), 5.0)
                .expect("линия корректна"),
        );
        layer.baseline_scale = scale;
        layer.baseline_rotate = rotate;
        layer
    }

    #[test]
    fn pick_square_prefers_higher_layer_and_checks_zone() {
        let candidates = [
            SquareHitCandidate { layer: 0, point: BaselinePoint::A, screen: (100.0, 100.0) },
            SquareHitCandidate { layer: 2, point: BaselinePoint::B, screen: (103.0, 102.0) },
            SquareHitCandidate { layer: 1, point: BaselinePoint::B, screen: (200.0, 200.0) },
        ];
        assert_eq!(
            pick_square(&candidates, (100.0, 100.0), 6.0),
            Some((2, BaselinePoint::B)),
            "пересекающиеся зоны выигрывает верхний на сцене слой 2"
        );
        assert_eq!(
            pick_square(&candidates, (194.5, 205.5), 6.0),
            Some((1, BaselinePoint::B))
        );
        assert_eq!(pick_square(&candidates, (10.0, 10.0), 6.0), None);
        assert_eq!(pick_square(&candidates, (107.0, 94.0), 6.0), None);
    }

    #[test]
    fn symmetric_roles_keep_other_point_fixed_for_both_checkboxes() {
        for (grabbed, fixed) in [(BaselinePoint::A, BaselinePoint::B), (BaselinePoint::B, BaselinePoint::A)] {
            let mut layer = layer_with_line(true, true);
            let (orig_a, orig_b) = layer.baseline.unwrap().world_points(&layer);
            let target = Vec2::new(135.0, -95.0);
            let mut session = BaselineDragSession::begin(7, grabbed, &layer, 5.0).expect("сессия создана");
            assert_eq!(session.layer, 7);
            assert_eq!(session.point, grabbed);

            for step in 1..=5 {
                let p = target * (step as f32 / 5.0);
                session.update(&mut layer, Some(p));
                let (wa, wb) = layer.baseline.unwrap().world_points(&layer);
                let fixed_pos = if fixed == BaselinePoint::A { wa } else { wb };
                let moved_pos = if grabbed == BaselinePoint::A { wa } else { wb };
                let expected_fixed = if fixed == BaselinePoint::A { orig_a } else { orig_b };
                assert!(
                    (fixed_pos - expected_fixed).length() < 1e-2,
                    "якорь сдвинулся для {grabbed:?}: {fixed_pos} != {expected_fixed}"
                );
                if step > 1 {
                    assert!((moved_pos - p).length() < 1e-2, "захваченная точка не у курсора: {moved_pos} != {p}");
                }
            }
            assert!(layer.bounds.max_x > layer.bounds.min_x);
            assert!(layer.quad_corners().iter().all(|c| c.z == SURFACE_Z));
        }
    }

    #[test]
    fn scale_only_slides_along_line_without_rotation_and_never_crosses_anchor() {
        let mut layer = layer_with_line(true, false);
        let start_rotation = layer.rotation;
        let start_half = layer.half_size();
        let (orig_a, orig_b) = layer.baseline.unwrap().world_points(&layer);
        let v0 = orig_b - orig_a;
        let mut session = BaselineDragSession::begin(0, BaselinePoint::B, &layer, 20.0).unwrap();

        // Курсор сбоку от линии и дальше по ней: движение только вдоль v0, угол не меняется.
        let sideways = Vec2::new(-v0.y, v0.x).normalize_or_zero() * 80.0;
        let cursor = orig_a + v0 * 2.0 + sideways;
        assert!(session.update(&mut layer, Some(cursor)));
        let (wa, wb) = layer.baseline.unwrap().world_points(&layer);
        assert!((wa - orig_a).length() < 1e-2);
        assert!((wb - (orig_a + v0 * 2.0)).length() < 1e-2, "B не на прямой AB: {wb:?}");
        assert!((layer.rotation - start_rotation).abs() < 1e-6);
        assert!((layer.half_size().x / start_half.x - 2.0).abs() < 1e-4);

        // Курсор далеко за спиной якоря: точка не перескакивает через якорь и линия не нулевая.
        session.update(&mut layer, Some(orig_a - v0 * 5.0));
        let (wa, wb) = layer.baseline.unwrap().world_points(&layer);
        assert!((wb - wa).length() >= 20.0 - 1e-2, "линия короче минимума: {}", (wb - wa).length());
        assert!((wb - wa).dot(v0) > 0.0, "точка перескочила через якорь");
        assert!(layer.half_size().x >= MIN_HALF_SIDE_METERS && layer.half_size().y >= MIN_HALF_SIDE_METERS);
        assert!((wa - orig_a).length() < 1e-2);
    }

    #[test]
    fn rotate_only_moves_point_on_circle_keeping_length_and_size() {
        let mut layer = layer_with_line(false, true);
        let start_half = layer.half_size();
        let start_rotation = layer.rotation;
        let (orig_a, orig_b) = layer.baseline.unwrap().world_points(&layer);
        let v0 = orig_b - orig_a;
        let mut session = BaselineDragSession::begin(0, BaselinePoint::B, &layer, 20.0).unwrap();

        // Курсор в 3 раза дальше от якоря, повёрнут на 60° от направления линии.
        let dir = rotate_vec(v0.normalize(), 60f32.to_radians());
        let cursor = orig_a + dir * (v0.length() * 3.0);
        assert!(session.update(&mut layer, Some(cursor)));
        let (wa, wb) = layer.baseline.unwrap().world_points(&layer);
        assert!((wa - orig_a).length() < 1e-2);
        assert!(((wb - wa).length() - v0.length()).abs() < 1e-2, "длина линии при одном повороте изменилась");
        assert!((layer.half_size() - start_half).length() < 1e-4, "размер растра при одном повороте изменился");
        assert!((layer.rotation - (start_rotation + 60f32.to_radians())).abs() < 1e-4);
        let expected_b = orig_a + rotate_vec(v0, 60f32.to_radians());
        assert!((wb - expected_b).length() < 1e-2, "B не на окружности: {wb} != {expected_b}");
    }

    #[test]
    fn unchecked_both_disables_grab_and_rollback_restores_start() {
        let mut disabled = layer_with_line(false, false);
        assert!(BaselineDragSession::begin(0, BaselinePoint::B, &disabled, 20.0).is_none());
        disabled.baseline = None;
        disabled.baseline_scale = true;
        assert!(BaselineDragSession::begin(0, BaselinePoint::B, &disabled, 20.0).is_none());

        let mut layer = layer_with_line(true, true);
        let bounds = layer.bounds;
        let rotation = layer.rotation;
        let mut session = BaselineDragSession::begin(0, BaselinePoint::A, &layer, 20.0).unwrap();
        session.update(&mut layer, Some(Vec2::new(400.0, -300.0)));
        assert_ne!(layer.bounds, bounds);
        session.rollback(&mut layer);
        assert_eq!(layer.bounds, bounds);
        assert!((layer.rotation - rotation).abs() < 1e-7);
    }
}
