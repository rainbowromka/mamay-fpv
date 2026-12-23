/// Документ сцены редактора рельефа.
///
/// Документ описывает границы и содержимое сцены и существует независимо
/// от GPU-ресурсов (см. `docs/AI.md`, раздел 7): рендерер лишь отображает
/// его данные. XY — плоскость карты, Z — вертикальная ось вверх.
use glam::{Vec2, Vec3};

use crate::mesh::{LineVertex, Vertex};

/// Половина границы сцены по X и Y в метрах: сцена занимает `-2000…2000` м
/// по обеим осям (4 × 4 км). Центр сцены — начало координат.
pub const SCENE_HALF_EXTENT: f32 = 2000.0;

/// Высота исходной плоской поверхности (условный снег): Z = 0.
pub const SURFACE_Z: f32 = 0.0;

/// Лестница допустимых шагов координатной сетки в метрах (1-2-5 × 10ⁿ).
pub const GRID_STEP_LADDER: [f32; 11] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0,
];

/// Целевое число строк сетки по вертикали поля зрения: шаг выбирается так,
/// чтобы сетка оставалась читаемой при любом масштабе камеры.
const GRID_LINES_IN_VIEW: f32 = 20.0;

/// Основные (более яркие) линии сетки идут через каждые `GRID_MAJOR_EVERY` шагов.
pub const GRID_MAJOR_EVERY: usize = 5;

const GRID_MINOR_COLOR: Vec3 = Vec3::new(0.32, 0.33, 0.37);
const GRID_MAJOR_COLOR: Vec3 = Vec3::new(0.52, 0.53, 0.58);

/// Максимальное число вершин сетки: минимальный шаг 1 м на всю сцену.
pub const MAX_GRID_VERTICES: usize = (2 * SCENE_HALF_EXTENT as usize + 1) * 4;

/// Приподнятие линий над поверхностью как доля шага сетки: устраняет
/// «борьбу глубин» с поверхностью на любой дистанции обзора.
pub fn line_lift(step: f32) -> f32 {
    step * 0.02
}

/// Документ сцены: границы карты и её исходное плоское содержимое.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneDocument {
    /// Половина размера сцены по X и Y в метрах.
    pub half_extent: f32,
}

impl Default for SceneDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneDocument {
    /// Новый документ с границами по умолчанию `-2000…2000` м по X и Y.
    pub const fn new() -> Self {
        Self { half_extent: SCENE_HALF_EXTENT }
    }

    /// Размер сцены по X и Y в метрах (4 × 4 км по умолчанию).
    pub fn size(&self) -> f32 {
        2.0 * self.half_extent
    }

    /// Радиус сферы с центром в начале координат, описанной вокруг сцены;
    /// используется для наведения камеры на всю сцену.
    pub fn bounding_radius(&self) -> f32 {
        Vec2::splat(self.half_extent).length()
    }

    /// Лежит ли точка в границах сцены по X и Y.
    pub fn contains_xy(&self, point: Vec3) -> bool {
        point.x.abs() <= self.half_extent && point.y.abs() <= self.half_extent
    }

    /// Индексы плоской поверхности: два треугольника по четырём углам.
    pub const SURFACE_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

    /// Вершины плоской белой поверхности: углы сцены на высоте Z = 0,
    /// нормаль везде +Z (вверх).
    pub fn surface_vertices(&self) -> [Vertex; 4] {
        let extent = self.half_extent;
        let normal = Vec3::Z;
        [
            Vertex { position: Vec3::new(-extent, -extent, SURFACE_Z), normal },
            Vertex { position: Vec3::new(extent, -extent, SURFACE_Z), normal },
            Vertex { position: Vec3::new(extent, extent, SURFACE_Z), normal },
            Vertex { position: Vec3::new(-extent, extent, SURFACE_Z), normal },
        ]
    }

    /// Шаг сетки для заданной высоты камеры над поверхностью: ближайший шаг
    /// лестницы 1-2-5 × 10ⁿ, дающий около [`GRID_LINES_IN_VIEW`] строк в поле
    /// зрения. На высотах ниже 20 м шаг не опускается ниже 1 м.
    pub fn grid_step_for_height(&self, camera_height: f32) -> f32 {
        let target = camera_height.max(0.0) / GRID_LINES_IN_VIEW;
        GRID_STEP_LADDER
            .iter()
            .copied()
            .find(|&step| step >= target)
            .unwrap_or(GRID_STEP_LADDER[GRID_STEP_LADDER.len() - 1])
    }

    /// Вершины линий сетки заданного шага, покрывающих сцену целиком.
    /// Основные линии (через каждые [`GRID_MAJOR_EVERY`] шагов) ярче мелких;
    /// все линии приподняты над поверхностью на [`line_lift`].
    pub fn grid_lines(&self, step: f32) -> Vec<LineVertex> {
        debug_assert!(step >= 1.0, "шаг сетки меньше минимального шага буфера");
        debug_assert!(step <= self.half_extent, "шаг сетки больше сцены");
        let extent = self.half_extent;
        let z = line_lift(step);
        let lines_per_direction = (self.size() / step) as usize + 1;
        let mut vertices = Vec::with_capacity(lines_per_direction * 4);
        for index in 0..lines_per_direction {
            let offset = -extent + index as f32 * step;
            let major = index % GRID_MAJOR_EVERY == 0;
            let color = if major { GRID_MAJOR_COLOR } else { GRID_MINOR_COLOR };
            // Линия вдоль X на фиксированной Y.
            vertices.push(LineVertex::new(Vec3::new(-extent, offset, z), color));
            vertices.push(LineVertex::new(Vec3::new(extent, offset, z), color));
            // Линия вдоль Y на фиксированной X.
            vertices.push(LineVertex::new(Vec3::new(offset, -extent, z), color));
            vertices.push(LineVertex::new(Vec3::new(offset, extent, z), color));
        }
        vertices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{indices_are_valid, triangles_have_area};

    #[test]
    fn default_document_covers_four_kilometers() {
        let scene = SceneDocument::new();
        assert_eq!(scene.half_extent, 2000.0);
        assert_eq!(scene.size(), 4000.0);
        assert!(scene.contains_xy(Vec3::new(2000.0, -2000.0, 0.0)));
        assert!(scene.contains_xy(Vec3::ZERO));
        assert!(!scene.contains_xy(Vec3::new(2000.0005, 0.0, 0.0)));
        assert!(!scene.contains_xy(Vec3::new(0.0, -2000.001, 0.0)));
    }

    #[test]
    fn surface_is_flat_square_with_corners_at_bounds() {
        let scene = SceneDocument::new();
        let vertices = scene.surface_vertices();
        assert_eq!(vertices.len(), 4);
        let expected = [
            Vec3::new(-2000.0, -2000.0, 0.0),
            Vec3::new(2000.0, -2000.0, 0.0),
            Vec3::new(2000.0, 2000.0, 0.0),
            Vec3::new(-2000.0, 2000.0, 0.0),
        ];
        for (vertex, position) in vertices.iter().zip(expected) {
            assert_eq!(vertex.position, position);
            assert_eq!(vertex.normal, Vec3::Z);
        }
        assert!(indices_are_valid(&SceneDocument::SURFACE_INDICES, vertices.len()));
        assert!(triangles_have_area(&vertices, &SceneDocument::SURFACE_INDICES));
    }

    #[test]
    fn bounding_radius_reaches_scene_corners() {
        let scene = SceneDocument::new();
        let radius = scene.bounding_radius();
        assert!((radius - 2000.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
        for vertex in scene.surface_vertices() {
            assert!(vertex.position.length() <= radius + 1e-3);
        }
    }

    #[test]
    fn grid_step_follows_ladder_and_grows_with_height() {
        let scene = SceneDocument::new();
        let mut previous = 0.0f32;
        for height in [0.0, 5.0, 19.9, 20.0, 20.1, 100.0, 999.0, 5000.0, 40_000.0] {
            let step = scene.grid_step_for_height(height);
            assert!(GRID_STEP_LADDER.contains(&step), "шаг вне лестницы: {step}");
            assert!(step >= previous, "шаг уменьшился с ростом высоты: {step} < {previous}");
            previous = step;
        }
        assert_eq!(scene.grid_step_for_height(0.0), 1.0);
        assert_eq!(scene.grid_step_for_height(19.9), 1.0);
        assert_eq!(scene.grid_step_for_height(20.0), 1.0);
        assert_eq!(scene.grid_step_for_height(20.1), 2.0);
        assert_eq!(scene.grid_step_for_height(100.0), 5.0);
        assert_eq!(scene.grid_step_for_height(999.0), 50.0);
        assert_eq!(scene.grid_step_for_height(5000.0), 500.0);
        assert_eq!(scene.grid_step_for_height(40_000.0), 2000.0);
    }

    #[test]
    fn grid_covers_scene_on_ladder_steps() {
        let scene = SceneDocument::new();
        for &step in &GRID_STEP_LADDER {
            let grid = scene.grid_lines(step);
            let lines_per_direction = (scene.size() / step) as usize + 1;
            assert_eq!(grid.len(), lines_per_direction * 4);
            assert!(grid.len().is_multiple_of(2), "каждая линия должна состоять из двух вершин");
            for vertex in &grid {
                assert_eq!(vertex.position.z, line_lift(step));
                assert!(scene.contains_xy(vertex.position));
                // Одна из координат лежит на линии сетки (кратна шагу).
                let on_grid = |value: f32| {
                    let rem = value.rem_euclid(step);
                    rem < 1e-4 || step - rem < 1e-4
                };
                assert!(
                    on_grid(vertex.position.x) || on_grid(vertex.position.y),
                    "вершина вне линий сетки: {:?}",
                    vertex.position
                );
            }
            // Основные линии ярче и идут через каждые GRID_MAJOR_EVERY шагов,
            // начиная с края сцены (-2000 не обязано быть кратным 5 × шаг).
            let major: Vec<&LineVertex> =
                grid.iter().filter(|vertex| vertex.color == GRID_MAJOR_COLOR).collect();
            let minor: Vec<&LineVertex> =
                grid.iter().filter(|vertex| vertex.color == GRID_MINOR_COLOR).collect();
            assert!(!major.is_empty(), "основные линии отсутствуют при шаге {step}");
            assert_eq!(major.len() + minor.len(), grid.len());
            let major_luminance = major[0].color.x + major[0].color.y + major[0].color.z;
            let minor_luminance = minor[0].color.x + minor[0].color.y + minor[0].color.z;
            assert!(major_luminance > minor_luminance);
            let expected_offsets: Vec<f32> = (0..)
                .map(|k| -scene.half_extent + k as f32 * step * GRID_MAJOR_EVERY as f32)
                .take_while(|&offset| offset <= scene.half_extent + 1e-4)
                .collect();
            assert_eq!(major.len(), expected_offsets.len() * 4);
            let matches_offset =
                |value: f32| expected_offsets.iter().any(|&o| (value - o).abs() < 1e-3);
            for vertex in &major {
                assert!(
                    matches_offset(vertex.position.x) || matches_offset(vertex.position.y),
                    "основная линия не совпадает с лестницей шагов: {:?}",
                    vertex.position
                );
            }
        }
    }

    #[test]
    fn finest_grid_fits_preallocated_buffer() {
        let scene = SceneDocument::new();
        assert_eq!(scene.grid_lines(1.0).len(), MAX_GRID_VERTICES);
    }
}
