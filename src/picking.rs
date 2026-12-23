/// Луч указателя и пересечения со сценой.
///
/// Луч строится из положения указателя мыши через обратное преобразование
/// матрицы вида-проекции (см. [`crate::camera::Camera::screen_to_ray`])
/// и используется для диагностики координат и будущего выделения.
use glam::Vec3;

/// Прямой луч в мировых координатах: точка начала и единичное направление.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    /// Создаёт луч; направление приводится к единичной длине.
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self { origin, direction: direction.normalize_or_zero() }
    }

    /// Точка луча на расстоянии `t` от начала.
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }

    /// Находит расстояние до пересечения с горизонтальной плоскостью `z = plane_z`
    /// (плоскость XY — `plane_z = 0`); `None`, если луч параллелен плоскости
    /// или пересекает её за спиной.
    pub fn horizontal_plane_intersection(&self, plane_z: f32) -> Option<f32> {
        if self.direction.z.abs() < 1e-8 {
            return None;
        }
        let t = (plane_z - self.origin.z) / self.direction.z;
        (t >= 0.0).then_some(t)
    }

    /// Находит ближайшее расстояние до пересечения с ориентированным по осям
    /// параллелепипедом (метод плоскостей-пластин); `None`, если луч мимо.
    /// Луч, начинающийся внутри, выходит через ближайшую границу при `t > 0`;
    /// начало на границе даёт `t = 0`.
    pub fn aabb_intersection(&self, min: Vec3, max: Vec3) -> Option<f32> {
        let mut t_enter = f32::NEG_INFINITY;
        let mut t_exit = f32::INFINITY;

        for axis in 0..3 {
            let origin = self.origin[axis];
            let direction = self.direction[axis];
            let (lo, hi) = (min[axis], max[axis]);

            if direction.abs() < 1e-8 {
                // Луч параллелен плоскостям данной оси: начало должно лежать
                // между ними, иначе пересечения нет.
                if origin < lo || origin > hi {
                    return None;
                }
                continue;
            }

            let mut enter = (lo - origin) / direction;
            let mut exit = (hi - origin) / direction;
            if enter > exit {
                std::mem::swap(&mut enter, &mut exit);
            }
            t_enter = t_enter.max(enter);
            t_exit = t_exit.min(exit);
            if t_enter > t_exit {
                return None;
            }
        }

        if t_enter >= 0.0 {
            Some(t_enter)
        } else if t_exit >= 0.0 {
            // Начало внутри (или на границе): ближайшая видимая точка —
            // выход через противоположную грань.
            Some(t_exit)
        } else {
            None
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f32 = 1e-4;

    /// Единичный ящик (0…1)³ для проверок пересечения с границами.
    fn unit_box() -> (Vec3, Vec3) {
        (Vec3::ZERO, Vec3::ONE)
    }

    #[test]
    fn constructor_normalizes_direction() {
        let ray = Ray::new(Vec3::ZERO, Vec3::new(3.0, 0.0, 4.0));
        assert!((ray.direction.length() - 1.0).abs() < 1e-6);
        assert!((ray.direction.x - 0.6).abs() < 1e-6);
        assert!((ray.direction.z - 0.8).abs() < 1e-6);
    }

    #[test]
    fn point_at_distance_combines_origin_and_direction() {
        let ray = Ray::new(Vec3::new(1.0, 2.0, 3.0), Vec3::Z);
        assert_eq!(ray.at(2.5), Vec3::new(1.0, 2.0, 5.5));
    }

    #[test]
    fn downward_ray_hits_xy_plane_at_expected_distance() {
        let ray = Ray::new(Vec3::new(2.0, -3.0, 5.0), Vec3::NEG_Z);
        let t = ray
            .horizontal_plane_intersection(0.0)
            .expect("луч вниз должен пересечь плоскость XY");
        assert!((t - 5.0).abs() < EPSILON);
        assert_eq!(ray.at(t), Vec3::new(2.0, -3.0, 0.0));
    }

    #[test]
    fn downward_ray_keeps_kilometer_scale_coordinates() {
        // Координаты километрового порядка сохраняются без заметной потери
        // точности: попадание совпадает с проекцией начала луча на XY.
        let origin = Vec3::new(1500.5, -1999.25, 300.0);
        let ray = Ray::new(origin, Vec3::NEG_Z);
        let t = ray
            .horizontal_plane_intersection(0.0)
            .expect("луч вниз должен пересечь плоскость XY");
        let hit = ray.at(t);
        assert!((hit.x - origin.x).abs() < 1e-3, "потеря точности по X: {hit:?}");
        assert!((hit.y - origin.y).abs() < 1e-3, "потеря точности по Y: {hit:?}");
        assert!(hit.z.abs() < 1e-6);
    }

    #[test]
    fn oblique_ray_hits_xy_plane_at_scaled_distance() {
        // Направление (0, 0, -1) после нормализации даёт z-компоненту -1/√2,
        // поэтому до z = 0 от z = 10 луч проходит 10√2.
        let ray = Ray::new(Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.0, 0.0, -1.0));
        let t = ray.horizontal_plane_intersection(0.0).unwrap();
        assert!((t - 10.0).abs() < EPSILON);
    }

    #[test]
    fn ray_parallel_to_xy_plane_never_intersects() {
        let ray = Ray::new(Vec3::new(0.0, 0.0, 3.0), Vec3::X);
        assert_eq!(ray.horizontal_plane_intersection(0.0), None);
        // Нулевое направление после нормализации также не пересекает.
        let zero = Ray::new(Vec3::ZERO, Vec3::ZERO);
        assert_eq!(zero.horizontal_plane_intersection(0.0), None);
    }

    #[test]
    fn ray_pointing_up_from_above_plane_misses_behind() {
        let ray = Ray::new(Vec3::new(0.0, 0.0, 4.0), Vec3::Z);
        assert_eq!(ray.horizontal_plane_intersection(0.0), None);
    }

    #[test]
    fn ray_from_below_hits_plane_above() {
        let ray = Ray::new(Vec3::new(1.0, 1.0, -2.0), Vec3::Z);
        let t = ray.horizontal_plane_intersection(0.0).unwrap();
        assert!((t - 2.0).abs() < EPSILON);
        assert_eq!(ray.at(t), Vec3::new(1.0, 1.0, 0.0));
    }

    #[test]
    fn ray_directed_at_box_center_hits_near_face() {
        let (min, max) = unit_box();
        let ray = Ray::new(Vec3::new(6.0, 0.5, 0.5), Vec3::NEG_X);
        let t = ray.aabb_intersection(min, max).expect("луч вдоль -X должен попасть в ящик");
        assert!((t - 5.0).abs() < EPSILON, "грань x = 1 в пяти метрах, получено {t}");
        assert!((ray.at(t).x - 1.0).abs() < EPSILON);
    }

    #[test]
    fn ray_missing_box_returns_none() {
        let (min, max) = unit_box();
        let ray = Ray::new(Vec3::new(6.0, 0.5, 0.5), Vec3::X);
        assert_eq!(ray.aabb_intersection(min, max), None);
        // Над ящиком, движение вбок: мимо.
        let above = Ray::new(Vec3::new(0.0, 0.0, 6.0), Vec3::new(0.0, 1.0, 0.0).normalize());
        assert_eq!(above.aabb_intersection(min, max), None);
    }

    #[test]
    fn ray_starting_inside_box_exits_through_boundary() {
        let (min, max) = unit_box();
        let ray = Ray::new(Vec3::new(0.5, 0.5, 0.5), Vec3::X);
        let t = ray.aabb_intersection(min, max).expect("луч из центра должен выйти через грань");
        assert!((t - 0.5).abs() < EPSILON);
    }

    #[test]
    fn ray_through_box_edge_still_intersects() {
        let (min, max) = unit_box();
        // Касательный луч по ребру y = 1, z = 1 параллелен оси X.
        let ray = Ray::new(Vec3::new(-5.0, 1.0, 1.0), Vec3::X);
        let t = ray.aabb_intersection(min, max).unwrap();
        assert!((ray.at(t) - Vec3::new(0.0, 1.0, 1.0)).length() < EPSILON);
    }

    #[test]
    fn ray_hits_kilometer_scale_box_before_xy_plane() {
        // Ящик километрового масштаба (сцена 4 × 4 км, высота 4 км):
        // луч вниз входит в его боковую грань раньше, чем достигнет
        // плоскости XY.
        let (min, max) = (Vec3::splat(-2000.0), Vec3::splat(2000.0));
        let ray = Ray::new(Vec3::new(3000.0, 0.0, 1500.0), Vec3::new(-1.0, 0.0, -0.45));
        let box_t = ray.aabb_intersection(min, max).expect("луч должен попасть в ящик");
        let plane_t = ray.horizontal_plane_intersection(0.0).expect("луч должен достичь плоскости");
        assert!(box_t < plane_t, "ящик ближе плоскости: {box_t} !< {plane_t}");
        let hit = ray.at(box_t);
        assert!((hit.x - 2000.0).abs() < 1e-2, "попадание не на грани x = 2000: {hit:?}");
        assert!((hit.z - 1050.0).abs() < 1.0, "неожиданная высота попадания: {hit:?}");
    }
}
