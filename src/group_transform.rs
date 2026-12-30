//! Групповые операции над всеми растровыми слоями документа разом: сдвиг и
//! масштабирование по известному расстоянию в метрах.
//!
//! Обе операции сохраняют относительное положение, углы и локальные точки базисных
//! линий (`rel`) слоёв: меняются только центры (при сдвиге) либо центры относительно
//! общей середины опорного отрезка и полуразмеры (при масштабе). Участвуют все слои
//! списка, включая скрытые. Модуль не зависит от окна и GPU: `App` переводит курсор
//! в точку плоскости `SURFACE_Z` и вызывает методы жеста/сессии.

use glam::{Vec2, Vec3};

use crate::scene::RasterLayer;

/// Минимальная экранная длина опорного отрезка при постановке второй точки
/// (в физических пикселях окна): ближе этой длины точка 2 не ставится.
pub const MIN_GROUP_SCALE_LENGTH_PX: f32 = 20.0;

/// Цвет опорной линии и квадратиков группового масштабирования (тёплый янтарный,
/// отличный от голубой линии привязки и красной рамки выделения).
pub const GROUP_SCALE_MARKER_COLOR: Vec3 = Vec3::new(1.0, 0.65, 0.15);

/// Сторона пустого квадратика опорной точки в экранных пикселях (не зависит от зума).
pub const GROUP_SCALE_SQUARE_SIDE_PX: f32 = 7.0;

/// Активный жест группового перетаскивания от нажатия ЛКМ до отпускания.
/// Сдвиг в каждый момент считается от положения курсора и центров слоёв на
/// момент нажатия, а не суммой мелких приращений — возврат курсора в точку
/// нажатия точно возвращает исходные центры без накопления погрешностей.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupMoveDrag {
    start_point: Vec2,
    start_centers: Vec<Vec2>,
    last_delta: Vec2,
}

impl GroupMoveDrag {
    /// Начинает жест в точке плоскости `start_point`, запоминая центры всех слоёв.
    pub fn begin(start_point: Vec2, layers: &[RasterLayer]) -> Self {
        Self {
            start_point,
            start_centers: layers.iter().map(RasterLayer::center).collect(),
            last_delta: Vec2::ZERO,
        }
    }

    /// Переводит центры всех слоёв на вектор от точки нажатия до `current_point`.
    /// Возвращает `true`, только если вектор сдвига изменился с прошлого вызова
    /// и слои обновлены.
    pub fn update(&mut self, layers: &mut [RasterLayer], current_point: Option<Vec2>) -> bool {
        let Some(current_point) = current_point else {
            return false;
        };
        let delta = current_point - self.start_point;
        if delta == self.last_delta {
            return false;
        }
        self.last_delta = delta;
        for (layer, start_center) in layers.iter_mut().zip(self.start_centers.iter().copied()) {
            let half = layer.half_size();
            layer.set_center_and_half_size(start_center + delta, half);
        }
        true
    }

    /// Возвращает центры всех слоёв к значениям на момент нажатия кнопки мыши,
    /// не меняя их размеры и углы.
    pub fn rollback(&self, layers: &mut [RasterLayer]) {
        for (layer, start_center) in layers.iter_mut().zip(self.start_centers.iter().copied()) {
            let half = layer.half_size();
            layer.set_center_and_half_size(start_center, half);
        }
    }
}

/// Сессия группового масштабирования по двум мировым точкам плоскости `Z = 0`.
/// До нажатия «Применить» документ сцены не меняется: сессия только хранит
/// две опорные точки и их экранные/мировые параметры. После постановки второй
/// точки `is_pointing()` становится `false`, но маркеры остаются на сцене,
/// пока сессия не будет применена, отменена по `Esc` или вытеснена другим режимом.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupScaleSession {
    a_world: Option<Vec2>,
    b_world: Option<Vec2>,
}

impl GroupScaleSession {
    pub fn start() -> Self {
        Self { a_world: None, b_world: None }
    }

    pub fn a_world(&self) -> Option<Vec2> {
        self.a_world
    }

    pub fn b_world(&self) -> Option<Vec2> {
        self.b_world
    }

    /// Идёт ли активное указание точек (вторая точка ещё не поставлена).
    pub fn is_pointing(&self) -> bool {
        self.b_world.is_none()
    }

    /// Поставлены ли обе опорные точки.
    pub fn has_points(&self) -> bool {
        self.a_world.is_some() && self.b_world.is_some()
    }

    /// Текущая длина опорного отрезка на сцене в метрах (когда обе точки есть).
    pub fn length_meters(&self) -> Option<f32> {
        match (self.a_world, self.b_world) {
            (Some(a), Some(b)) => Some((b - a).length()),
            _ => None,
        }
    }

    /// Клик ЛКМ в режиме указания: первый ставит точку 1, второй — точку 2,
    /// если экранное расстояние между ними не меньше
    /// [`MIN_GROUP_SCALE_LENGTH_PX`]. Возвращает `true`, если состояние сессии
    /// изменилось. После постановки обеих точек клики игнорируются.
    pub fn click(&mut self, point_world: Vec2, screen_distance_px: Option<f32>) -> bool {
        if !point_world.is_finite() || !self.is_pointing() {
            return false;
        }
        if self.a_world.is_none() {
            self.a_world = Some(point_world);
            return true;
        }
        if screen_distance_px.is_none_or(|d| d < MIN_GROUP_SCALE_LENGTH_PX) {
            return false;
        }
        self.b_world = Some(point_world);
        true
    }

    /// Масштабирует все слои (включая скрытые) относительно середины отрезка:
    /// центры переходят в `mid + (center - mid) * k`, полуразмеры в `half * k`,
    /// углы и точки `baseline` (`rel`) не меняются. При невалидных данных
    /// возвращает `None` и ничего не меняет. При успехе возвращает применённый `k`.
    pub fn apply(&self, layers: &mut [RasterLayer], real_meters: f32) -> Option<f32> {
        let (Some(a), Some(b)) = (self.a_world, self.b_world) else {
            return None;
        };
        let current_length = (b - a).length();
        let k = scale_factor_for_length(current_length, real_meters)?;
        let mid = (a + b) * 0.5;
        for layer in layers.iter_mut() {
            let half = layer.half_size() * k;
            let center = mid + (layer.center() - mid) * k;
            layer.set_center_and_half_size(center, half);
        }
        Some(k)
    }
}

/// Разбор поля «Реальное расстояние, м»: принимает точку и запятую как
/// десятичный разделитель, обрезает пробелы по краям. Возвращает `Some`
/// только для положительного конечного числа (0, отрицательные, NaN и inf
/// отклоняются).
pub fn parse_real_meters(input: &str) -> Option<f32> {
    let normalized = input.trim().replace(',', ".");
    if normalized.is_empty() {
        return None;
    }
    let value: f32 = normalized.parse().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

/// Коэффициент масштаба `real_meters / current_length` или `None`, если длина
/// или введённое расстояние неположительны/неконечны либо коэффициент не
/// конечный или не положительный.
pub fn scale_factor_for_length(current_length: f32, real_meters: f32) -> Option<f32> {
    if !current_length.is_finite()
        || current_length <= 0.0
        || !real_meters.is_finite()
        || real_meters <= 0.0
    {
        return None;
    }
    let k = real_meters / current_length;
    (k.is_finite() && k > 0.0).then_some(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::baseline::Baseline;
    use crate::scene::{Rect, SceneDocument};
    use std::path::PathBuf;

    fn test_layers() -> Vec<RasterLayer> {
        let mut scene = SceneDocument::new();
        let mut first = RasterLayer::new("первый".to_owned(), PathBuf::from("a.png"), 200, 100);
        first.bounds = Rect::new(-150.0, -50.0, -50.0, 50.0);
        first.rotation = 0.4;
        first.baseline = Baseline::from_world(
            &first,
            Vec2::new(-130.0, 0.0),
            Vec2::new(-70.0, 10.0),
            1.0,
        );
        let mut second = RasterLayer::new("второй".to_owned(), PathBuf::from("b.png"), 100, 100);
        second.bounds = Rect::new(80.0, 120.0, 180.0, 220.0);
        second.visible = false;
        scene.add_raster_layer(first);
        scene.add_raster_layer(second);
        scene.raster_layers
    }

    #[test]
    fn moves_all_layers_including_hidden_and_preserves_sizes_angles_and_baselines() {
        let mut layers = test_layers();
        let before = layers.clone();
        let rel_before: Vec<_> = layers.iter().map(|l| l.baseline.map(|b| (b.a, b.b))).collect();

        let mut drag = GroupMoveDrag::begin(Vec2::new(300.0, -200.0), &layers);
        assert!(drag.update(&mut layers, Some(Vec2::new(350.0, -170.0))));

        let delta = Vec2::new(50.0, 30.0);
        for i in 0..layers.len() {
            assert!((layers[i].center() - (before[i].center() + delta)).length() < 1e-4);
            assert_eq!(layers[i].half_size(), before[i].half_size());
            assert_eq!(layers[i].rotation, before[i].rotation);
            assert_eq!(layers[i].visible, before[i].visible);
            let rel_after = layers[i].baseline.map(|b| (b.a, b.b));
            assert_eq!(rel_after, rel_before[i]);
        }

        let world_line_before = before[0].baseline.unwrap().world_points(&before[0]).1;
        let world_line_after = layers[0].baseline.unwrap().world_points(&layers[0]).1;
        assert!((world_line_after - (world_line_before + delta)).length() < 1e-3);

        let pair_delta_before = before[1].center() - before[0].center();
        let pair_delta_after = layers[1].center() - layers[0].center();
        assert!((pair_delta_after - pair_delta_before).length() < 1e-4);
    }

    #[test]
    fn repeated_and_return_updates_do_not_accumulate_drift() {
        let mut layers = test_layers();
        let original_centers: Vec<Vec2> = layers.iter().map(RasterLayer::center).collect();
        let start = Vec2::new(10.0, 20.0);
        let mut drag = GroupMoveDrag::begin(start, &layers);

        assert!(drag.update(&mut layers, Some(start + Vec2::new(100.0, 0.0))));
        assert!(!drag.update(&mut layers, Some(start + Vec2::new(100.0, 0.0))));
        assert!(!drag.update(&mut layers, None));
        assert!(drag.update(&mut layers, Some(start + Vec2::new(100.0, 500.0))));
        assert!(drag.update(&mut layers, Some(start)));

        for (layer, center) in layers.iter().zip(original_centers) {
            assert!((layer.center() - center).length() < 1e-5);
        }
    }

    #[test]
    fn rollback_restores_exact_start_centers() {
        let mut layers = test_layers();
        let original_centers: Vec<Vec2> = layers.iter().map(RasterLayer::center).collect();
        let mut drag = GroupMoveDrag::begin(Vec2::ZERO, &layers);
        drag.update(&mut layers, Some(Vec2::new(777.0, -333.0)));
        drag.rollback(&mut layers);
        for (layer, center) in layers.iter().zip(original_centers) {
            assert_eq!(layer.center(), center);
        }
    }

    #[test]
    fn scale_session_places_two_points_and_rejects_close_second_point() {
        let mut session = GroupScaleSession::start();
        assert!(session.is_pointing());
        assert!(!session.has_points());
        assert_eq!(session.length_meters(), None);

        assert!(session.click(Vec2::new(10.0, 20.0), None));
        assert_eq!(session.a_world(), Some(Vec2::new(10.0, 20.0)));
        assert!(session.is_pointing());

        // Слишком близкая точка (19.9 px < 20 px) или непроецируемая (None) не ставится.
        assert!(!session.click(Vec2::new(20.0, 20.0), Some(19.9)));
        assert!(!session.click(Vec2::new(20.0, 20.0), None));
        assert_eq!(session.b_world(), None);

        assert!(session.click(Vec2::new(110.0, 20.0), Some(20.0)));
        assert!(session.has_points());
        assert!(!session.is_pointing());
        assert!((session.length_meters().unwrap() - 100.0).abs() < 1e-4);

        // После постановки обеих точек клики больше не меняют сессию.
        assert!(!session.click(Vec2::new(500.0, 500.0), Some(500.0)));
        assert_eq!(session.b_world(), Some(Vec2::new(110.0, 20.0)));
    }

    #[test]
    fn scale_session_scales_all_layers_about_midpoint_with_exact_factor() {
        let mut layers = test_layers();
        let mut mid_layer = RasterLayer::new("центр".to_owned(), PathBuf::from("c.png"), 100, 100);
        mid_layer.bounds = Rect::new(-20.0, -10.0, 20.0, 10.0);
        layers.push(mid_layer);
        let before = layers.clone();
        let baseline_len_before: f32 = {
            let (a, b) = layers[0].baseline.unwrap().world_points(&layers[0]);
            (b - a).length()
        };

        // Точки A=(-50, -50), B=(50, 50) → отрезок 100√2 м, середина (0, 0).
        let mut session = GroupScaleSession::start();
        session.click(Vec2::new(-50.0, -50.0), None);
        session.click(Vec2::new(50.0, 50.0), Some(40.0));
        let real = session.length_meters().unwrap() * 2.0;
        let k = session.apply(&mut layers, real).unwrap();
        assert!((k - 2.0).abs() < 1e-6, "ожидался k=2, получен {k}");

        let midpoint_after = (session.a_world().unwrap() + session.b_world().unwrap()) * 0.5;
        assert_eq!(midpoint_after, Vec2::ZERO);
        for (after, prev) in layers.iter().zip(&before) {
            let expected_center = (prev.center() - Vec2::ZERO) * 2.0;
            assert!((after.center() - expected_center).length() < 1e-3, "{:?}", after.center());
            assert!((after.half_size() - prev.half_size() * 2.0).length() < 1e-4);
            assert_eq!(after.rotation, prev.rotation);
            assert_eq!(after.baseline.map(|b| (b.a, b.b)), prev.baseline.map(|b| (b.a, b.b)));
            assert_eq!(after.visible, prev.visible);
        }
        assert!(!layers[1].visible, "скрытый слой остался скрытым, но тоже масштабирован");
        assert!((layers[1].center() - before[1].center() * 2.0).length() < 1e-3);

        let (wa, wb) = layers[0].baseline.unwrap().world_points(&layers[0]);
        assert!(((wb - wa).length() - baseline_len_before * 2.0).abs() < 1e-2);
        let pair_dist_before = (before[2].center() - before[0].center()).length();
        let pair_dist_after = (layers[2].center() - layers[0].center()).length();
        assert!((pair_dist_after - pair_dist_before * 2.0).abs() < 1e-2);

        // Середина вне начала координат: точки (100, 100) и (300, 100) → mid=(200, 100).
        let mut session2 = GroupScaleSession::start();
        session2.click(Vec2::new(100.0, 100.0), None);
        session2.click(Vec2::new(300.0, 100.0), Some(100.0));
        assert_eq!(session2.length_meters(), Some(200.0));
        let centers_before_second: Vec<Vec2> = layers.iter().map(RasterLayer::center).collect();
        session2.apply(&mut layers, 100.0);
        // При k=0.5 середина (200, 100) остаётся неподвижной, все центры идут к ней.
        for (layer, prev_center) in layers.iter().zip(centers_before_second) {
            let expected = Vec2::new(200.0, 100.0) + (prev_center - Vec2::new(200.0, 100.0)) * 0.5;
            assert!((layer.center() - expected).length() < 1e-3);
        }
    }

    #[test]
    fn scale_session_rejects_invalid_inputs_without_mutating_layers() {
        let mut layers = test_layers();
        let before = layers.clone();

        let mut only_a = GroupScaleSession::start();
        only_a.click(Vec2::ZERO, None);
        assert_eq!(only_a.apply(&mut layers, 100.0), None);

        let mut full = GroupScaleSession::start();
        full.click(Vec2::ZERO, None);
        full.click(Vec2::new(100.0, 0.0), Some(50.0));
        for bad in [0.0, -10.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(full.apply(&mut layers, bad), None, "принято значение {bad}");
        }
        assert_eq!(layers, before, "при ошибке валидации сцена не меняется");
        assert!(full.has_points(), "при ошибке валидации точки остаются");

        assert_eq!(scale_factor_for_length(0.0, 100.0), None);
        assert_eq!(scale_factor_for_length(f32::INFINITY, 100.0), None);
        assert_eq!(scale_factor_for_length(1e-30, 1e30), None, "переполнение k");
    }

    #[test]
    fn parse_real_meters_accepts_comma_and_dot_and_rejects_garbage() {
        assert_eq!(parse_real_meters("150"), Some(150.0));
        assert_eq!(parse_real_meters("150.25"), Some(150.25));
        assert_eq!(parse_real_meters("150,25"), Some(150.25));
        assert_eq!(parse_real_meters("  2,5  "), Some(2.5));
        for bad in ["", "   ", "0", "0,0", "-5", "abc", "NaN", "inf", "Infinity", "1,2,3"] {
            assert_eq!(parse_real_meters(bad), None, "принято: {bad:?}");
        }
    }
}
