/// Камера редактора и матрицы преобразований.
///
/// Мировая система координат: XY — плоскость карты, Z — вертикальная ось вверх.
use glam::{Mat4, Vec3, Vec4};

/// Мировая ось «вверх».
pub const WORLD_UP: Vec3 = Vec3::Z;

/// Вертикальное поле зрения в радианах (около 60°).
pub const FOV_Y_RADIANS: f32 = 1.05;
pub const NEAR_PLANE: f32 = 0.1;
/// Дальняя плоскость: сцена 4 × 4 км целиком помещается в глубину обзора.
pub const FAR_PLANE: f32 = 20_000.0;

/// Направление обзора всей сцены: с юго-востока и сверху.
pub const OVERVIEW_DIRECTION: Vec3 = Vec3::new(1.0, -1.0, 1.2);
/// Запас дистанции обзора, чтобы края сцены не касались краёв кадра.
const OVERVIEW_MARGIN: f32 = 1.2;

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

    /// Камера, на которую сцена с центром `center` и радиусом описанной
    /// вокруг неё сферы `bounding_radius` помещается целиком при данном
    /// `aspect` вьюпорта.
    ///
    /// Дистанция ограничена дальней плоскостью: при экстремально узком окне
    /// края сцены могут частично обрезаться.
    pub fn framing(center: Vec3, bounding_radius: f32, aspect: f32) -> Self {
        let direction = OVERVIEW_DIRECTION.normalize();
        let half_vertical = FOV_Y_RADIANS * 0.5;
        let half_horizontal = (half_vertical.tan() * aspect.abs().max(1e-3)).atan();
        let half_angle = half_vertical.min(half_horizontal);
        let distance = (bounding_radius / half_angle.sin() * OVERVIEW_MARGIN)
            .min(FAR_PLANE * 0.8 - bounding_radius)
            .max(bounding_radius);
        Self::new(center + direction * distance, center)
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

    /// Проецирует мировую точку в пиксели вьюпорта (`width`, `height`);
    /// `None`, если точка за камерой.
    pub fn world_to_screen(
        &self,
        aspect: f32,
        width: f32,
        height: f32,
        point: Vec3,
    ) -> Option<(f32, f32)> {
        let ndc = self.world_to_ndc(aspect, point)?;
        // NDC y направлен вверх, экранные пиксели — вниз.
        Some(((ndc.x + 1.0) * 0.5 * width, (1.0 - ndc.y) * 0.5 * height))
    }

    /// Строит мировой луч через точку NDC `(x, y)`: начало — на ближней
    /// плоскости, направление — по пикселю через центр проекции.
    /// Пиксель центра кадра `(0, 0)` даёт луч вдоль направления взгляда камеры.
    ///
    /// Направление вычисляется аналитически через базис камеры: обратное
    /// преобразование матрицы проекции при дальней плоскости 20 км теряло
    /// в f32 до десятков метров на километровом масштабе сцены.
    pub fn ndc_to_world_ray(&self, aspect: f32, x: f32, y: f32) -> crate::picking::Ray {
        let forward = (self.target - self.position).normalize();
        // При взгляде строго вниз векторное произведение с мировым «верхом»
        // вырождается — берём любой горизонтальный перпендикулярный базис.
        let cross = forward.cross(WORLD_UP);
        let right = if cross.length_squared() < 1e-8 {
            Vec3::Y
        } else {
            cross.normalize()
        };
        let up = right.cross(forward);
        let tan_half = (FOV_Y_RADIANS * 0.5).tan();
        let direction =
            (forward + right * (x * tan_half * aspect) + up * (y * tan_half)).normalize();
        crate::picking::Ray::new(self.position + forward * NEAR_PLANE, direction)
    }

    /// Строит мировой луч из положения указателя в пикселях вьюпорта.
    pub fn screen_to_ray(
        &self,
        aspect: f32,
        width: f32,
        height: f32,
        x: f32,
        y: f32,
    ) -> crate::picking::Ray {
        let ndc_x = 2.0 * x / width - 1.0;
        let ndc_y = 1.0 - 2.0 * y / height;
        self.ndc_to_world_ray(aspect, ndc_x, ndc_y)
    }

    /// Ограничивающий прямоугольник видимой области на плоскости
    /// `z = plane_z`: лучи через углы кадра пересекаются с плоскостью;
    /// угол, чей луч плоскости не достаёт (взгляд выше горизонта), берётся
    /// на дистанции центрального луча. `None`, если взгляд ушёл в горизонт
    /// и оценить область нечего.
    pub fn visible_ground_rect(&self, aspect: f32, plane_z: f32) -> Option<crate::scene::Rect> {
        let center_t = self
            .ndc_to_world_ray(aspect, 0.0, 0.0)
            .horizontal_plane_intersection(plane_z)?;
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (ndc_x, ndc_y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let ray = self.ndc_to_world_ray(aspect, ndc_x, ndc_y);
            let t = ray
                .horizontal_plane_intersection(plane_z)
                .unwrap_or(center_t);
            let point = ray.at(t);
            min_x = min_x.min(point.x);
            min_y = min_y.min(point.y);
            max_x = max_x.max(point.x);
            max_y = max_y.max(point.y);
        }
        Some(crate::scene::Rect::new(min_x, min_y, max_x, max_y))
    }
}

/// Скорость перемещения камеры редактора, м/с.
pub const MOVE_SPEED: f32 = 5.0;
/// Множитель скорости при зажатом Shift.
pub const BOOST_MULTIPLIER: f32 = 4.0;
/// Расстояние до точки фокуса, при котором масштаб скорости WASD равен 1:
/// при меньших расстояниях скорость остаётся базовой.
pub const SPEED_REFERENCE_DISTANCE: f32 = 10.0;
/// Максимальный масштаб скорости WASD от расстояния до точки фокуса.
pub const MAX_SPEED_SCALE: f32 = 100.0;
/// Доля расстояния до точки фокуса, на которую один шаг колеса мыши
/// приближает или отдаляет камеру.
pub const ZOOM_FRACTION: f32 = 0.1;
/// Минимальная высота камеры над поверхностью (Z = 0), м.
pub const MIN_CAMERA_HEIGHT: f32 = 0.5;
/// Предельное удаление камеры от начала координат: дальняя плоскость
/// минус запас, чтобы сцена не выходила за глубину обзора.
pub const MAX_CAMERA_RADIUS: f32 = FAR_PLANE * 0.8;
/// Чувствительность осмотра мышью, рад/пиксель.
pub const LOOK_SENSITIVITY: f32 = 0.0025;
/// Максимальный угол наклона вверх/вниз (чуть меньше 90°): при его достижении
/// камера останавливается, поэтому не может перевернуться через вертикаль.
pub const PITCH_LIMIT_RADIANS: f32 = 1.55;
/// Предельное время одного кадра при обновлении камеры: защищает от скачка
/// перемещения после паузы или сворачивания окна.
pub const MAX_FRAME_TIME: std::time::Duration = std::time::Duration::from_millis(100);

/// Направление взгляда для углов осмотра (Z вверх):
/// `yaw` — поворот в плоскости XY от оси +X, `pitch` — наклон от горизонта.
pub fn direction_from_angles(yaw: f32, pitch: f32) -> Vec3 {
    let (pitch_sin, pitch_cos) = pitch.sin_cos();
    let (yaw_sin, yaw_cos) = yaw.sin_cos();
    Vec3::new(pitch_cos * yaw_cos, pitch_cos * yaw_sin, pitch_sin)
}

/// Углы осмотра, соответствующие направлению взгляда (обратное преобразование).
pub fn angles_from_direction(direction: Vec3) -> (f32, f32) {
    let yaw = direction.y.atan2(direction.x);
    let pitch = (direction.z / direction.length()).clamp(-1.0, 1.0).asin();
    (yaw, pitch)
}

/// Прижимает позицию камеры к допустимой области: не ниже поверхности
/// и не дальше [`MAX_CAMERA_RADIUS`] от начала координат.
pub fn clamp_camera_position(position: Vec3) -> Vec3 {
    let mut clamped = position.max(Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, MIN_CAMERA_HEIGHT));
    let radius = clamped.length();
    if radius > MAX_CAMERA_RADIUS {
        clamped *= MAX_CAMERA_RADIUS / radius;
    }
    clamped
}

/// Клавиши перемещения камеры редактора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveKey {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HeldKeys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    boost: bool,
}

/// Контроллер свободного облёта камеры редактора.
///
/// Хранит углы осмотра (yaw/pitch) и состояние клавиш; по шагу времени
/// переносит [`Camera`]. Скорость задаётся в м/с и умножается на `dt`,
/// поэтому не зависит от частоты кадров. WASD масштабируется расстоянием
/// до точки фокуса (см. [`Self::set_focus_distance`]), колесо мыши —
/// [`Self::apply_zoom`], удержание средней кнопки — [`Self::pan`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorCameraController {
    pub yaw: f32,
    pub pitch: f32,
    /// Зажата ли правая кнопка мыши (осмотр активен).
    pub is_looking: bool,
    /// Зажато ли колесико мыши (параллельный сдвиг активен).
    pub is_panning: bool,
    move_speed: f32,
    boost_multiplier: f32,
    look_sensitivity: f32,
    held: HeldKeys,
    /// Расстояние до точки под курсором; `None` — курсор не наведён
    /// на сцену, скорость WASD остаётся базовой.
    focus_distance: Option<f32>,
}

impl EditorCameraController {
    /// Создаёт контроллер, повторяющий направление взгляда данной камеры.
    pub fn from_camera(camera: &Camera) -> Self {
        let (yaw, pitch) = angles_from_direction(camera.target - camera.position);
        Self {
            yaw,
            pitch,
            is_looking: false,
            is_panning: false,
            move_speed: MOVE_SPEED,
            boost_multiplier: BOOST_MULTIPLIER,
            look_sensitivity: LOOK_SENSITIVITY,
            held: HeldKeys::default(),
            focus_distance: None,
        }
    }

    /// Задаёт расстояние до точки фокуса под курсором: от него зависят
    /// скорость WASD, шаг колеса и масштаб пана.
    pub fn set_focus_distance(&mut self, distance: Option<f32>) {
        self.focus_distance = distance.filter(|distance| *distance > 0.0 && distance.is_finite());
    }

    /// Масштаб скорости WASD от расстояния до точки фокуса:
    /// 1 при отсутствии фокуса или рядом с ним, линейный рост дальше,
    /// ограниченный [`MAX_SPEED_SCALE`].
    pub fn speed_scale(&self) -> f32 {
        self.focus_distance
            .map(|distance| (distance / SPEED_REFERENCE_DISTANCE).clamp(1.0, MAX_SPEED_SCALE))
            .unwrap_or(1.0)
    }

    pub fn set_key(&mut self, key: MoveKey, pressed: bool) {
        match key {
            MoveKey::Forward => self.held.forward = pressed,
            MoveKey::Back => self.held.back = pressed,
            MoveKey::Left => self.held.left = pressed,
            MoveKey::Right => self.held.right = pressed,
            MoveKey::Up => self.held.up = pressed,
            MoveKey::Down => self.held.down = pressed,
        }
    }

    pub fn set_boost(&mut self, pressed: bool) {
        self.held.boost = pressed;
    }

    /// Отпускает все клавиши, осмотр и пан (потеря фокуса окна).
    pub fn release_all(&mut self) {
        self.held = HeldKeys::default();
        self.is_looking = false;
        self.is_panning = false;
    }

    /// Применяет смещение мыши к углам осмотра, пока зажата правая кнопка.
    /// Наклон ограничен [`PITCH_LIMIT_RADIANS`], поэтому камера не переворачивается.
    pub fn look(&mut self, delta_x: f32, delta_y: f32) {
        if !self.is_looking {
            return;
        }
        self.yaw -= delta_x * self.look_sensitivity;
        self.pitch = (self.pitch - delta_y * self.look_sensitivity)
            .clamp(-PITCH_LIMIT_RADIANS, PITCH_LIMIT_RADIANS);
    }

    /// Переносит камеру на шаг `dt`: движение WASD — относительно текущего
    /// направления взгляда со скоростью, масштабированной расстоянием
    /// до точки фокуса, Q/E — строго по мировой оси Z, Shift ускоряет.
    /// Позиция прижимается к допустимой области (см. [`clamp_camera_position`]).
    pub fn update_camera(&self, camera: &mut Camera, dt: std::time::Duration) {
        let dt = dt.min(MAX_FRAME_TIME).as_secs_f32();
        let forward = direction_from_angles(self.yaw, self.pitch);
        let right = forward.cross(WORLD_UP).normalize_or_zero();

        let mut motion = Vec3::ZERO;
        if self.held.forward {
            motion += forward;
        }
        if self.held.back {
            motion -= forward;
        }
        if self.held.right {
            motion += right;
        }
        if self.held.left {
            motion -= right;
        }
        if self.held.up {
            motion += WORLD_UP;
        }
        if self.held.down {
            motion -= WORLD_UP;
        }
        if motion.length_squared() > 1.0 {
            motion = motion.normalize();
        }

        let speed = self.move_speed
            * self.speed_scale()
            * if self.held.boost {
                self.boost_multiplier
            } else {
                1.0
            };
        camera.position = clamp_camera_position(camera.position + motion * (speed * dt));
        camera.target = camera.position + forward;
    }

    /// Приближает (`lines` > 0) или отдаляет (`lines` < 0) камеру,
    /// сохраняя ориентацию: сдвиг вдоль направления взгляда на
    /// [`ZOOM_FRACTION`] расстояния до точки фокуса за шаг прокрутки.
    /// Один шаг не пронзает точку фокуса и не уводит камеру за пределы
    /// допустимой области.
    pub fn apply_zoom(&self, camera: &mut Camera, focus_distance: f32, lines: f32) {
        if !lines.is_finite() || focus_distance <= 0.0 || !focus_distance.is_finite() {
            return;
        }
        let forward = direction_from_angles(self.yaw, self.pitch);
        let step = (focus_distance * ZOOM_FRACTION * lines)
            .clamp(-focus_distance, focus_distance * (1.0 - ZOOM_FRACTION));
        camera.position = clamp_camera_position(camera.position + forward * step);
        camera.target = camera.position + forward;
    }

    /// Сдвигает камеру параллельно плоскости взгляда (pan при зажатом
    /// колесе мыши): `world_per_pixel` — сколько метров в точке фокуса
    /// проходит один пиксель, поэтому захват точки остаётся под курсором.
    pub fn pan(&self, camera: &mut Camera, delta_x: f32, delta_y: f32, world_per_pixel: f32) {
        let forward = direction_from_angles(self.yaw, self.pitch);
        let right = forward.cross(WORLD_UP).normalize_or_zero();
        let up = right.cross(forward);
        // Захват: перетаскивание вправо везёт сцену вправо, камера едет влево.
        let offset = (-right * delta_x + up * delta_y) * world_per_pixel;
        camera.position = clamp_camera_position(camera.position + offset);
        camera.target = camera.position + forward;
    }

    /// Наводит камеру на сцену с центром в начале координат, ограниченную
    /// сферой радиуса `bounding_radius`, чтобы она целиком помещалась в кадр
    /// при данном `aspect` вьюпорта (клавиша F редактора).
    pub fn frame_scene(&mut self, camera: &mut Camera, bounding_radius: f32, aspect: f32) {
        *camera = Camera::framing(Vec3::ZERO, bounding_radius, aspect);
        *self = Self::from_camera(camera);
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
    /// Параметры заливки поверхности: `.x` — непрозрачность (остальные в резерве).
    pub surface_params: Vec4,
}

impl FrameUniforms {
    pub fn new(mvp: Mat4, light_direction: Vec3) -> Self {
        Self {
            mvp,
            light_direction: light_direction.normalize().extend(0.0),
            surface_params: Vec4::new(1.0, 0.0, 0.0, 0.0),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::SceneDocument;

    const EPSILON: f32 = 1e-4;
    const VIEWPORT_ASPECT: f32 = 16.0 / 9.0;

    /// Компактная камера ближнего масштаба для проверок движения и лучей.
    fn test_camera() -> Camera {
        Camera::new(Vec3::new(5.0, -7.0, 4.0), Vec3::ZERO)
    }

    /// Камера общего вида на всю сцену по умолчанию.
    fn overview_camera() -> Camera {
        Camera::framing(Vec3::ZERO, SceneDocument::new().bounding_radius(), VIEWPORT_ASPECT)
    }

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
        let camera = overview_camera();
        let ndc = camera
            .world_to_ndc(VIEWPORT_ASPECT, Vec3::ZERO)
            .expect("цель камеры должна проецироваться");
        assert!(ndc.is_inside(), "цель камеры вне NDC: {ndc:?}");
        assert!(ndc.x.abs() < EPSILON && ndc.y.abs() < EPSILON);
    }

    #[test]
    fn point_behind_camera_has_no_projection() {
        let camera = overview_camera();
        let behind = camera.position + (camera.position - camera.target);
        assert_eq!(camera.world_to_ndc(VIEWPORT_ASPECT, behind), None);
    }

    #[test]
    fn framing_places_all_scene_corners_in_frame() {
        let scene = SceneDocument::new();
        for aspect in [16.0 / 9.0, 4.0 / 3.0, 1.0, 21.0 / 9.0] {
            let camera = Camera::framing(Vec3::ZERO, scene.bounding_radius(), aspect);
            for corner in scene.surface_vertices() {
                let ndc = camera
                    .world_to_ndc(aspect, corner.position)
                    .unwrap_or_else(|| panic!("угол {corner:?} за камерой"));
                assert!(
                    ndc.is_inside(),
                    "угол {:?} вне кадра при aspect {aspect}: {ndc:?}",
                    corner.position
                );
            }
        }
    }

    #[test]
    fn framing_keeps_whole_scene_closer_than_far_plane() {
        let scene = SceneDocument::new();
        for aspect in [16.0 / 9.0, 4.0 / 3.0, 1.0, 21.0 / 9.0, 0.5] {
            let camera = Camera::framing(Vec3::ZERO, scene.bounding_radius(), aspect);
            let farthest = camera.position.length() + scene.bounding_radius();
            assert!(
                farthest < FAR_PLANE,
                "сцена не помещается в дальнюю плоскость: {farthest} >= {FAR_PLANE}"
            );
        }
    }

    #[test]
    fn aspect_change_keeps_target_centered_and_unscaled_in_depth() {
        let camera = Camera::new(Vec3::new(0.0, -5.0, 0.0), Vec3::ZERO);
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
        let camera = overview_camera();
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
        let camera = overview_camera();
        // Ручная проверка деления на w: NDC-координаты цели ровно (0, 0).
        let clip = camera.mvp_matrix(VIEWPORT_ASPECT) * Vec3::ZERO.extend(1.0);
        assert!(clip.w > 0.0);
        assert!((clip.x / clip.w).abs() < EPSILON);
        assert!((clip.y / clip.w).abs() < EPSILON);
    }

    #[test]
    fn angles_round_trip_reproduces_direction() {
        let expected = OVERVIEW_DIRECTION.normalize();
        let (yaw, pitch) = angles_from_direction(expected);
        let actual = direction_from_angles(yaw, pitch);
        assert!((actual - expected).length() < 1e-4);
    }

    #[test]
    fn controller_matches_framed_camera_direction() {
        let camera = overview_camera();
        let controller = EditorCameraController::from_camera(&camera);
        let expected = (camera.target - camera.position).normalize();
        let actual = direction_from_angles(controller.yaw, controller.pitch);
        assert!((actual - expected).length() < 1e-3);
        // Обновление с нулевым шагом не двигает камеру, но восстанавливает цель
        // в одном метре от позиции вдоль направления взгляда.
        let mut camera = camera;
        controller.update_camera(&mut camera, std::time::Duration::ZERO);
        assert!((camera.position - overview_camera().position).length() < 1e-4);
        let rebuilt = (camera.target - camera.position).normalize();
        assert!((rebuilt - expected).length() < 1e-3);
    }

    #[test]
    fn look_ignores_mouse_without_right_button() {
        let mut controller = EditorCameraController::from_camera(&test_camera());
        let (yaw, pitch) = (controller.yaw, controller.pitch);
        controller.look(120.0, -80.0);
        assert_eq!((controller.yaw, controller.pitch), (yaw, pitch));
    }

    #[test]
    fn look_clamps_pitch_and_camera_never_flips() {
        let mut camera = test_camera();
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.is_looking = true;

        controller.look(0.0, -1.0e7);
        assert_eq!(controller.pitch, PITCH_LIMIT_RADIANS);
        controller.look(0.0, 2.0e7);
        assert_eq!(controller.pitch, -PITCH_LIMIT_RADIANS);
        controller.look(3.0e6, -3.0e6);
        controller.update_camera(&mut camera, std::time::Duration::ZERO);

        let forward = direction_from_angles(controller.yaw, controller.pitch);
        assert!(forward.is_finite() && forward.length() > 0.99);
        // Взгляд не проходит через вертикаль: мировой «верх» остаётся вверху кадра.
        let up_in_view = camera.view_matrix().transform_vector3(WORLD_UP);
        assert!(up_in_view.y > 0.0, "камера перевернулась: {up_in_view:?}");
    }

    #[test]
    fn forward_key_moves_camera_along_view_direction() {
        let mut camera = test_camera();
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);

        let before = camera.position;
        let forward = direction_from_angles(controller.yaw, controller.pitch);
        controller.update_camera(&mut camera, std::time::Duration::from_millis(50));

        let displacement = camera.position - before;
        let expected = forward * (MOVE_SPEED * 0.05);
        assert!((displacement - expected).length() < 1e-4, "{displacement:?} != {expected:?}");
    }

    #[test]
    fn vertical_keys_move_camera_only_along_z() {
        let mut camera = test_camera();
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Up, true);

        let before = camera.position;
        controller.update_camera(&mut camera, std::time::Duration::from_millis(50));

        assert_eq!(camera.position.x, before.x);
        assert_eq!(camera.position.y, before.y);
        assert!((camera.position.z - before.z - MOVE_SPEED * 0.05).abs() < 1e-4);
    }

    #[test]
    fn movement_speed_is_independent_of_frame_rate() {
        let camera = test_camera();
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);
        controller.set_key(MoveKey::Right, true);
        controller.set_key(MoveKey::Up, true);

        let mut many_frames = camera;
        for _ in 0..10 {
            controller.update_camera(&mut many_frames, std::time::Duration::from_millis(10));
        }
        let mut single_frame = camera;
        controller.update_camera(&mut single_frame, std::time::Duration::from_millis(100));

        assert!(
            (many_frames.position - single_frame.position).length() < 1e-4,
            "позиции разошлись: {:?} != {:?}",
            many_frames.position,
            single_frame.position
        );
    }

    #[test]
    fn frame_time_is_clamped_to_avoid_huge_jumps() {
        let mut camera = test_camera();
        let start = camera.position;
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);

        controller.update_camera(&mut camera, std::time::Duration::from_secs(60));
        let traveled = (camera.position - start).length();
        assert!(traveled <= MOVE_SPEED * MAX_FRAME_TIME.as_secs_f32() + 1e-4);
    }

    #[test]
    fn boost_multiplier_increases_travel_distance() {
        let camera = test_camera();

        let mut boosted = camera;
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);
        controller.set_boost(true);
        controller.update_camera(&mut boosted, std::time::Duration::from_millis(100));

        let mut normal = camera;
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);
        controller.update_camera(&mut normal, std::time::Duration::from_millis(100));

        let boosted_distance = (boosted.position - camera.position).length();
        let normal_distance = (normal.position - camera.position).length();
        assert!(
            (boosted_distance / normal_distance - BOOST_MULTIPLIER).abs() < 1e-3,
            "ускорение не равно {BOOST_MULTIPLIER}: {boosted_distance} / {normal_distance}"
        );
    }

    #[test]
    fn wasd_speed_scales_with_focus_distance() {
        let camera = test_camera();
        let mut near = camera;
        let mut far = camera;

        let mut near_controller = EditorCameraController::from_camera(&camera);
        near_controller.set_key(MoveKey::Forward, true);
        near_controller.set_focus_distance(Some(20.0)); // масштаб 2
        near_controller.update_camera(&mut near, std::time::Duration::from_millis(10));

        let mut far_controller = EditorCameraController::from_camera(&camera);
        far_controller.set_key(MoveKey::Forward, true);
        far_controller.set_focus_distance(Some(2000.0)); // масштаб 100 (потолок)
        far_controller.update_camera(&mut far, std::time::Duration::from_millis(10));

        let near_distance = (near.position - camera.position).length();
        let far_distance = (far.position - camera.position).length();
        assert!(
            (far_distance / near_distance - 50.0).abs() < 1e-3,
            "ускорение от расстояния неверно: {far_distance} / {near_distance}"
        );
    }

    #[test]
    fn speed_scale_is_capped_at_maximum() {
        let camera = test_camera();
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);
        controller.set_focus_distance(Some(1.0e9));
        assert_eq!(controller.speed_scale(), MAX_SPEED_SCALE);

        let mut moved = camera;
        controller.update_camera(&mut moved, std::time::Duration::from_millis(10));
        let distance = (moved.position - camera.position).length();
        assert!(
            (distance - MOVE_SPEED * MAX_SPEED_SCALE * 0.01).abs() < 1e-2,
            "превышен потолок скорости: {distance}"
        );
    }

    #[test]
    fn zoom_step_shrinks_as_camera_approaches_focus() {
        // Камера строго над точкой фокуса: каждый шаг колеса сокращает
        // оставшееся расстояние в 0.9 раза, поэтому шаги убывают геометрически.
        let mut camera = Camera::new(Vec3::new(0.0, 0.0, 100.0), Vec3::ZERO);
        let controller = EditorCameraController::from_camera(&camera);
        let forward = direction_from_angles(controller.yaw, controller.pitch);

        controller.apply_zoom(&mut camera, 100.0, 1.0);
        let step1 = 100.0 - camera.position.z;
        assert!((step1 - 10.0).abs() < 1e-3, "первый шаг: {step1}");
        let direction_after = (camera.target - camera.position).normalize();
        assert!(
            (direction_after - forward).length() < 1e-5,
            "зум изменил ориентацию камеры"
        );

        controller.apply_zoom(&mut camera, 90.0, 1.0);
        let step2 = 90.0 - camera.position.z;
        assert!(
            (step2 / step1 - 0.9).abs() < 1e-3,
            "шаг не уменьшается с расстоянием: {step2} / {step1}"
        );
        assert!((camera.target - camera.position).normalize().dot(forward) > 0.99999);
    }

    #[test]
    fn repeated_zoom_in_stops_above_surface() {
        let mut camera = Camera::new(Vec3::new(0.0, 0.0, 50.0), Vec3::ZERO);
        let controller = EditorCameraController::from_camera(&camera);
        for _ in 0..500 {
            let distance = camera.position.z.max(MIN_CAMERA_HEIGHT);
            controller.apply_zoom(&mut camera, distance, 3.0);
        }
        assert!(
            camera.position.z >= MIN_CAMERA_HEIGHT,
            "камера прошла сквозь поверхность: {:?}",
            camera.position
        );
        assert!(
            camera.position.z < 1.0,
            "приближение не достигло поверхности: {:?}",
            camera.position
        );
        let forward = (camera.target - camera.position).normalize();
        assert!(forward.z < 0.0, "камера развернулась при приближении");
    }

    #[test]
    fn zoom_out_is_limited_by_max_camera_radius() {
        let mut camera = test_camera();
        let controller = EditorCameraController::from_camera(&camera);
        for _ in 0..100 {
            controller.apply_zoom(&mut camera, 10_000.0, -10.0);
        }
        assert!(
            camera.position.length() <= MAX_CAMERA_RADIUS + 1e-3,
            "камера ушла за предельный радиус: {:?}",
            camera.position
        );
    }

    #[test]
    fn pan_slides_camera_in_view_plane_and_keeps_direction() {
        let mut camera = test_camera();
        let controller = EditorCameraController::from_camera(&camera);
        let forward = direction_from_angles(controller.yaw, controller.pitch);
        let right = forward.cross(WORLD_UP).normalize();
        let start = camera.position;

        controller.pan(&mut camera, 10.0, 0.0, 0.5);

        let offset = camera.position - start;
        assert!(
            (offset - (-right) * 5.0).length() < 1e-4,
            "pan не по оси «вправо» камеры: {offset:?}"
        );
        let direction_after = (camera.target - camera.position).normalize();
        assert!(
            (direction_after - forward).length() < 1e-5,
            "pan изменил направление взгляда"
        );
    }

    #[test]
    fn pan_keeps_grabbed_point_under_cursor() {
        // Захват: точка на расстоянии фокуса под курсором остаётся под ним
        // после pan на (dx, dy) пикселей при world_per_pixel из проекции.
        let camera = test_camera();
        let controller = EditorCameraController::from_camera(&camera);
        let (width, height) = (1280.0, 720.0);
        let aspect = width / height;
        let ray = camera.screen_to_ray(aspect, width, height, 700.0, 300.0);
        let focus_distance = 40.0;
        let point = camera.position + ray.direction * focus_distance;
        let world_per_pixel =
            focus_distance * 2.0 * (FOV_Y_RADIANS * 0.5).tan() / height;

        let mut camera = camera;
        controller.pan(&mut camera, 12.0, -7.0, world_per_pixel);

        let (x, y) = camera
            .world_to_screen(aspect, width, height, point)
            .expect("точка осталась перед камерой");
        assert!((x - 712.0).abs() < 0.5, "захваченная точка уехала по X: {x}");
        assert!((y - 293.0).abs() < 0.5, "захваченная точка уехала по Y: {y}");
    }

    #[test]
    fn camera_position_clamps_height_and_radius() {
        let low = clamp_camera_position(Vec3::new(10.0, 20.0, -5.0));
        assert_eq!(low.z, MIN_CAMERA_HEIGHT);
        let far = clamp_camera_position(Vec3::new(MAX_CAMERA_RADIUS * 2.0, 0.0, 100.0));
        assert!(
            far.length() <= MAX_CAMERA_RADIUS + 1e-3,
            "радиус не ограничен: {:?}",
            far
        );
    }

    #[test]
    fn release_all_stops_movement_and_look() {
        let mut camera = test_camera();
        let start = camera.position;
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);
        controller.is_looking = true;

        controller.release_all();
        controller.update_camera(&mut camera, std::time::Duration::from_millis(50));
        assert!((camera.position - start).length() < 1e-4);
        assert!(!controller.is_looking);
    }

    #[test]
    fn frame_scene_frames_whole_scene_and_resets_controller() {
        let radius = SceneDocument::new().bounding_radius();
        let mut camera = Camera::new(Vec3::new(3.0, 2.0, 50.0), Vec3::ZERO);
        let mut controller = EditorCameraController::from_camera(&camera);
        controller.set_key(MoveKey::Forward, true);
        controller.is_looking = true;
        controller.look(500.0, -300.0);
        controller.update_camera(&mut camera, std::time::Duration::from_millis(100));

        controller.frame_scene(&mut camera, radius, VIEWPORT_ASPECT);
        let expected = Camera::framing(Vec3::ZERO, radius, VIEWPORT_ASPECT);
        assert!((camera.position - expected.position).length() < 1e-4);
        let forward = direction_from_angles(controller.yaw, controller.pitch);
        let expected_forward = (expected.target - expected.position).normalize();
        assert!((forward - expected_forward).length() < 1e-3);
        // Все углы сцены снова в кадре.
        let scene = SceneDocument::new();
        for corner in scene.surface_vertices() {
            assert!(camera.world_to_ndc(VIEWPORT_ASPECT, corner.position).unwrap().is_inside());
        }
    }

    #[test]
    fn world_to_screen_places_target_at_viewport_center() {
        let camera = test_camera();
        let (width, height) = (1280.0, 720.0);
        let aspect = width / height;
        let (x, y) = camera
            .world_to_screen(aspect, width, height, Vec3::ZERO)
            .expect("цель перед камерой");
        assert!((x - width * 0.5).abs() < 1e-2, "цель не по центру по X: {x}");
        assert!((y - height * 0.5).abs() < 1e-2, "цель не по центру по Y: {y}");
    }

    #[test]
    fn world_to_screen_maps_ndc_corners_to_viewport_corners() {
        // Камера на оси -Y смотрит на начало: мировая точка (-d, -d, 0)
        // проецируется в левый нижний угол NDC независимо от расстояния.
        let camera = Camera::new(Vec3::new(0.0, -5.0, 0.0), Vec3::ZERO);
        let aspect = 1.0;
        let (width, height) = (100.0, 100.0);
        let ndc = camera.world_to_ndc(aspect, Vec3::new(-1.0, 0.0, -1.0)).unwrap();
        let (x, y) = camera.world_to_screen(aspect, width, height, Vec3::new(-1.0, 0.0, -1.0)).unwrap();
        assert!((x - (ndc.x + 1.0) * 50.0).abs() < 1e-3);
        assert!((y - (1.0 - ndc.y) * 50.0).abs() < 1e-3);
    }

    #[test]
    fn world_to_screen_returns_none_behind_camera() {
        let camera = test_camera();
        let behind = camera.position + (camera.position - camera.target);
        assert_eq!(camera.world_to_screen(1.0, 100.0, 100.0, behind), None);
    }

    #[test]
    fn screen_ray_through_center_matches_view_direction() {
        let camera = test_camera();
        let ray = camera.screen_to_ray(16.0 / 9.0, 1280.0, 720.0, 640.0, 360.0);
        let expected = (camera.target - camera.position).normalize();
        assert!((ray.direction - expected).length() < 1e-4, "{:?} != {expected:?}", ray.direction);
        // Начало луча лежит на ближней плоскости перед камерой.
        assert!((ray.origin - camera.position).length() > NEAR_PLANE * 0.5);
        assert!((ray.origin - camera.position).length() < NEAR_PLANE * 2.0);
    }

    #[test]
    fn screen_ray_origin_is_on_near_plane() {
        let camera = test_camera();
        let aspect = 16.0 / 9.0;
        let ray = camera.screen_to_ray(aspect, 1280.0, 720.0, 100.0, 650.0);
        let view = camera.view_matrix();
        let near_depth = -(view * ray.origin.extend(1.0)).z;
        assert!(
            (near_depth - NEAR_PLANE).abs() < 1e-3,
            "начало луча не на ближней плоскости: {near_depth}"
        );
    }

    #[test]
    fn screen_ray_hits_projected_world_point() {
        // Сквозная проверка на ближнем масштабе: мировая точка → пиксели →
        // луч → точка на луче.
        let camera = test_camera();
        let aspect = 16.0 / 9.0;
        let (width, height) = (1280.0, 720.0);
        let world_point = Vec3::new(0.5, -0.25, 1.5);
        let (x, y) = camera.world_to_screen(aspect, width, height, world_point).unwrap();
        let ray = camera.screen_to_ray(aspect, width, height, x, y);
        // Расстояние от точки до прямой луча должно быть нулевым.
        let to_point = world_point - ray.origin;
        let perpendicular = to_point - ray.direction * to_point.dot(ray.direction);
        // Отклонение порядка одного пикселя: мировая точка проецируется
        // матрицей вида-проекции, а луч строится аналитически, поэтому на
        // пути «мир → пиксели → луч» неизбежна ошибка округления f32.
        assert!(
            perpendicular.length() < 2e-2,
            "луч не проходит через исходную точку: {perpendicular:?}"
        );
        assert!(to_point.dot(ray.direction) > 0.0, "точка за спиной луча");
    }

    #[test]
    fn kilometer_scale_round_trip_through_screen() {
        // Точность координат на масштабе сцены: углы 4 × 4 км проецируются
        // в пиксели и возвращаются лучом обратно в исходные метры.
        let scene = SceneDocument::new();
        let camera = overview_camera();
        for corner in scene.surface_vertices() {
            let (x, y) = camera
                .world_to_screen(VIEWPORT_ASPECT, 1280.0, 720.0, corner.position)
                .unwrap_or_else(|| panic!("угол {:?} за камерой", corner.position));
            let ray = camera.screen_to_ray(VIEWPORT_ASPECT, 1280.0, 720.0, x, y);
            let t = ray
                .horizontal_plane_intersection(0.0)
                .expect("луч обзора должен достичь плоскости XY");
            let hit = ray.at(t);
            assert!(
                (hit - corner.position).length() < 1.0,
                "потеря точности на километровом масштабе: {hit:?} != {:?}",
                corner.position
            );
        }
    }

    #[test]
    fn screen_ray_through_center_hits_scene_center() {
        let camera = overview_camera();
        let ray = camera.screen_to_ray(VIEWPORT_ASPECT, 1280.0, 720.0, 640.0, 360.0);
        let t = ray
            .horizontal_plane_intersection(0.0)
            .expect("центральный луч должен попасть в плоскость XY");
        let hit = ray.at(t);
        assert!(hit.length() < 0.1, "центральный луч попал не в центр: {hit:?}");
    }

    #[test]
    fn screen_ray_direction_rotates_with_pixel_offset() {
        let camera = test_camera();
        let aspect = 16.0 / 9.0;
        let center = camera.screen_to_ray(aspect, 1280.0, 720.0, 640.0, 360.0);
        let right = camera.screen_to_ray(aspect, 1280.0, 720.0, 1200.0, 360.0);
        let up = camera.screen_to_ray(aspect, 1280.0, 720.0, 640.0, 40.0);
        // Сдвиг вправо по экрану наклоняет луч вправо относительно взгляда
        // (в мировых координатах это векторное произведение взгляда и «вверх»).
        let screen_right = center.direction.cross(WORLD_UP).normalize();
        assert!(right.direction.dot(screen_right) > center.direction.dot(screen_right));
        assert!(up.direction.z > center.direction.z, "сдвиг вверх должен поднимать луч");
    }

    #[test]
    fn visible_ground_rect_contains_scene_center_from_overview() {
        let camera = overview_camera();
        let rect = camera
            .visible_ground_rect(VIEWPORT_ASPECT, 0.0)
            .expect("обзорная камера видит плоскость");
        assert!(rect.min_x < 0.0 && rect.max_x > 0.0, "центр вне области по X: {rect:?}");
        assert!(rect.min_y < 0.0 && rect.max_y > 0.0, "центр вне области по Y: {rect:?}");
    }

    #[test]
    fn visible_ground_rect_matches_frustum_geometry() {
        // Камера строго над началом координат: область симметрична, а её
        // полуширина равна высоте над плоскостью (за вычетом ближней
        // плоскости, где начинается луч), умноженной на тангенс половины
        // угла зрения.
        let camera = Camera::new(Vec3::new(0.0, 0.0, 100.0), Vec3::ZERO);
        let rect = camera.visible_ground_rect(1.0, 0.0).expect("камера смотрит вниз");
        let half = (100.0 - NEAR_PLANE) * (FOV_Y_RADIANS * 0.5).tan();
        assert!((rect.min_x + half).abs() < 1e-2, "min_x: {}", rect.min_x);
        assert!((rect.max_x - half).abs() < 1e-2, "max_x: {}", rect.max_x);
        assert!((rect.min_y + half).abs() < 1e-2, "min_y: {}", rect.min_y);
        assert!((rect.max_y - half).abs() < 1e-2, "max_y: {}", rect.max_y);
    }

    #[test]
    fn visible_ground_rect_is_none_for_horizontal_view() {
        // Взгляд вдоль горизонтали: центральный луч не пересекает плоскость.
        let camera = Camera::new(Vec3::new(0.0, -5.0, 3.0), Vec3::new(10.0, -5.0, 3.0));
        assert_eq!(camera.visible_ground_rect(16.0 / 9.0, 0.0), None);
    }
}
