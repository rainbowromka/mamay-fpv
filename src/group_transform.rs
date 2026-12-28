//! Групповые операции над всеми растровыми слоями документа разом.
//!
//! Сдвиг всех растров двигает центры слоёв на общий вектор в плоскости XY:
//! размеры, углы поворота и локальные точки базисных линий (`rel`) не меняются,
//! поэтому привязки внутри картинок и взаимное положение растров сохраняются.
//! Участвуют все слои списка, включая скрытые. Модуль не зависит от окна и GPU:
//! `App` переводит курсор в точку плоскости `SURFACE_Z` и вызывает методы жеста.

use glam::Vec2;

use crate::scene::RasterLayer;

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
}
