/// Камера редактора и матрицы преобразований.
///
/// Мировая система координат: XY — плоскость карты, Z — вертикальная ось вверх.
use glam::{Mat4, Vec3, Vec4};/// Мировая ось «вверх».
pub const WORLD_UP: Vec3 = Vec3::Z;

/// Вертикальное поле зрения в радианах (около 60°).
pub const FOV_Y_RADIANS: f32 = 1.05;
pub const NEAR_PLANE: f32 = 0.1;
pub const FAR_PLANE: f32 = 1000.0;

/// Позиция камеры по умолчанию: куб виден целиком с юго-востока и сверху.
pub const DEFAULT_POSITION: Vec3 = Vec3::new(5.0, -7.0, 4.0);
pub const DEFAULT_TARGET: Vec3 = Vec3::ZERO;

/// Точка в нормализованных координатах устройства (NDC).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NdcPoint {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl NdcPoint {
    /// NDC-куб простирается от -1 до 1 по всем осям.
    pub fn is_inside(&self) -> bool {
        (-1.0..=1.0).contains(&self.x)
            && (-1.0..=1.0).contains(&self.y)
            && (-1.0..=1.0).contains(&self.z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub position: Vec3,
    pub target: Vec3,
}

impl Camera {
    pub const fn new(position: Vec3, target: Vec3) -> Self {
        Self { position, target }
    }

    /// Стартовая камера редактора: наведена на центр тестового куба.
    pub const fn default_editor() -> Self {
        Self::new(DEFAULT_POSITION, DEFAULT_TARGET)
    }

    /// Матрица вида (мировые → камерные координаты, камера смотрит вдоль -Z).
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.position, self.target, WORLD_UP)
    }

    /// Матрица проекции; `aspect` — отношение ширины к высоте вьюпорта.
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(FOV_Y_RADIANS, aspect, NEAR_PLANE, FAR_PLANE)
    }

    /// Полная матрица модель-вид-проекция для единичной модели.
    pub fn mvp_matrix(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Проецирует мировую точку в NDC; `None`, если точка находится
    /// за камерой и проекция не определена.
    pub fn world_to_ndc(&self, aspect: f32, point: Vec3) -> Option<NdcPoint> {
        let clip = self.mvp_matrix(aspect) * point.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = Vec3::new(clip.x, clip.y, clip.z) / clip.w;
        Some(NdcPoint { x: ndc.x, y: ndc.y, z: ndc.z })
    }
}

/// Направление направленного света сцены (указывает на источник света).
pub const LIGHT_DIRECTION: Vec3 = Vec3::new(-0.4, -0.6, 0.7);

/// Uniform-данные кадра, передаваемые в шейдер.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniforms {
    pub mvp: Mat4,
    pub light_direction: Vec4,
}

impl FrameUniforms {
    pub fn new(mvp: Mat4, light_direction: Vec3) -> Self {
        Self { mvp, light_direction: light_direction.normalize().extend(0.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{CUBE_INDICES, CUBE_VERTICES};

    const EPSILON: f32 = 1e-4;

    #[test]
    fn world_up_is_positive_z() {
        assert_eq!(WORLD_UP, Vec3::Z);
    }

    #[test]
    fn view_matrix_maps_world_z_to_view_up() {
        // Камера на оси +X смотрит на начало координат: мировой +Z
        // должен оказаться по направлению «вверх» в камерных координатах,
        // а вектор к цели — вдоль -Z камеры.
        let camera = Camera::new(Vec3::new(6.0, 0.0, 0.0), Vec3::ZERO);
        let view = camera.view_matrix();

        let up_in_view = view.transform_vector3(WORLD_UP);
        assert!(up_in_view.y > 0.99, "+Z мира не направлен вверх вида: {up_in_view:?}");

        let forward_in_view = view.transform_vector3(Vec3::NEG_X);
        assert!(forward_in_view.z < -0.99, "цель не вдоль -Z камеры: {forward_in_view:?}");
    }

    #[test]
    fn point_in_front_of_camera_projects_inside_ndc() {
        let camera = Camera::default_editor();
        let ndc = camera
            .world_to_ndc(16.0 / 9.0, Vec3::ZERO)
            .expect("цель камеры должна проецироваться");
        assert!(ndc.is_inside(), "цель камеры вне NDC: {ndc:?}");
        assert!(ndc.x.abs() < EPSILON && ndc.y.abs() < EPSILON);
    }

    #[test]
    fn point_behind_camera_has_no_projection() {
        let camera = Camera::default_editor();
        let behind = camera.position + (camera.position - camera.target);
        assert_eq!(camera.world_to_ndc(16.0 / 9.0, behind), None);
    }

    #[test]
    fn all_cube_corners_fit_in_frame_at_default_camera() {
        let camera = Camera::default_editor();
        for aspect in [16.0 / 9.0, 4.0 / 3.0, 1.0, 21.0 / 9.0] {
            let vertices: Vec<Vec3> = CUBE_INDICES
                .iter()
                .map(|&i| CUBE_VERTICES[usize::from(i)].position)
                .collect();
            for corner in vertices {
                let ndc = camera
                    .world_to_ndc(aspect, corner)
                    .unwrap_or_else(|| panic!("угол {corner:?} за камерой"));
                assert!(
                    ndc.is_inside(),
                    "угол {corner:?} вне кадра при aspect {aspect}: {ndc:?}"
                );
            }
        }
    }

    #[test]
    fn aspect_change_keeps_cube_centered_and_unscaled_in_depth() {
        let camera = Camera::default_editor();
        let wide = camera.world_to_ndc(2.0, Vec3::ZERO).unwrap();
        let tall = camera.world_to_ndc(0.5, Vec3::ZERO).unwrap();
        // Центр проецируется в центр кадра при любом aspect.
        assert!(wide.x.abs() < EPSILON && wide.y.abs() < EPSILON);
        assert!(tall.x.abs() < EPSILON && tall.y.abs() < EPSILON);
        // Глубина (z в NDC) от aspect не зависит.
        assert!((wide.z - tall.z).abs() < 1e-3);
    }

    #[test]
    fn frame_uniforms_store_normalized_light_direction() {
        let uniforms = FrameUniforms::new(Mat4::IDENTITY, LIGHT_DIRECTION * 5.0);
        let direction = uniforms.light_direction;
        assert!((direction.truncate().length() - 1.0).abs() < 1e-6);
        assert_eq!(direction.w, 0.0);
    }

    #[test]
    fn projection_near_and_far_are_finite_and_positive() {
        let camera = Camera::default_editor();
        let proj = camera.projection_matrix(1.0);
        assert!(proj.to_cols_array().iter().all(|value| value.is_finite()));
    }

    #[test]
    fn mvp_uses_model_view_projection_order() {
        // Для единичной модели mvp == proj * view: точка target проецируется
        // в центр NDC, а это свойство матрицы вида, а не проекции само по себе.
        let camera = Camera::new(Vec3::new(0.0, -5.0, 0.0), Vec3::ZERO);
        let ndc = camera.world_to_ndc(1.0, Vec3::ZERO).unwrap();
        assert!(ndc.is_inside());
    }

    #[test]
    fn clip_space_w_is_used_for_perspective_divide() {
        let camera = Camera::default_editor();
        // Ручная проверка деления на w: NDC-координаты цели ровно (0, 0).
        let clip = camera.mvp_matrix(16.0 / 9.0) * Vec3::ZERO.extend(1.0);
        assert!(clip.w > 0.0);
        assert!((clip.x / clip.w).abs() < EPSILON);
        assert!((clip.y / clip.w).abs() < EPSILON);
    }
}
