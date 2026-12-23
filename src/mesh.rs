/// Геометрические примитивы и проверки геометрии.
///
/// XY — плоскость карты, Z — вертикальная ось вверх.
use glam::{Vec3, Vec4};

/// Освещаемая вершина треугольника: позиция и нормаль.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
}

/// Вершина разомкнутой линии: позиция и цвет RGBA (альфа задаёт
/// прозрачность; смешивание включено в пайплайне линий). Поля — массивы,
/// чтобы структура не содержала выравнивающего паддинга (требование Pod).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

impl LineVertex {
    pub fn new(position: Vec3, color: Vec4) -> Self {
        Self { position: position.to_array(), color: color.to_array() }
    }
}

/// Длина цветных полуосей координат в метрах.
pub const AXIS_LENGTH: f32 = 3.0;
/// Половина размера диагностического маркера точки попадания луча.
pub const MARKER_HALF_SIZE: f32 = 0.15;

pub const AXIS_X_COLOR: Vec3 = Vec3::new(0.90, 0.25, 0.25);
pub const AXIS_Y_COLOR: Vec3 = Vec3::new(0.30, 0.85, 0.30);
pub const AXIS_Z_COLOR: Vec3 = Vec3::new(0.35, 0.50, 0.95);
const MARKER_COLOR: Vec3 = Vec3::new(1.0, 0.85, 0.15);

/// Цветные полуоси координат: +X — красная, +Y — зелёная, +Z — синяя.
/// `lift_z` — приподнятие над поверхностью: передаётся вместе с шагом сетки,
/// чтобы оси не «сраживались» с поверхностью по глубине на дистанции.
pub fn axes_lines(lift_z: f32) -> [LineVertex; 6] {
    let origin = Vec3::new(0.0, 0.0, lift_z);
    [
        LineVertex::new(origin, AXIS_X_COLOR.extend(1.0)),
        LineVertex::new(Vec3::new(AXIS_LENGTH, 0.0, lift_z), AXIS_X_COLOR.extend(1.0)),
        LineVertex::new(origin, AXIS_Y_COLOR.extend(1.0)),
        LineVertex::new(Vec3::new(0.0, AXIS_LENGTH, lift_z), AXIS_Y_COLOR.extend(1.0)),
        LineVertex::new(origin, AXIS_Z_COLOR.extend(1.0)),
        LineVertex::new(Vec3::new(0.0, 0.0, lift_z + AXIS_LENGTH), AXIS_Z_COLOR.extend(1.0)),
    ]
}

/// Диагностический крест-маркер в точке попадания луча указателя.
pub fn marker_lines(center: Vec3) -> [LineVertex; 6] {
    let half = Vec3::splat(MARKER_HALF_SIZE);
    let color = MARKER_COLOR.extend(1.0);
    [
        LineVertex::new(center - Vec3::new(half.x, 0.0, 0.0), color),
        LineVertex::new(center + Vec3::new(half.x, 0.0, 0.0), color),
        LineVertex::new(center - Vec3::new(0.0, half.y, 0.0), color),
        LineVertex::new(center + Vec3::new(0.0, half.y, 0.0), color),
        LineVertex::new(center - Vec3::new(0.0, 0.0, half.z), color),
        LineVertex::new(center + Vec3::new(0.0, 0.0, half.z), color),
    ]
}

/// Проверяет, что все индексы указывают на существующие вершины.
pub fn indices_are_valid(indices: &[u16], vertex_count: usize) -> bool {
    indices.iter().all(|&index| usize::from(index) < vertex_count)
}

/// Проверяет, что все треугольники имеют ненулевую площадь.
pub fn triangles_have_area(vertices: &[Vertex], indices: &[u16]) -> bool {
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let a = vertices[usize::from(triangle[0])].position;
            let b = vertices[usize::from(triangle[1])].position;
            let c = vertices[usize::from(triangle[2])].position;
            (b - a).cross(c - a).length_squared()
        })
        .all(|cross_squared| cross_squared > 1e-10)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Единичный квадрат в плоскости XY для проверки индексов и площадей.
    fn unit_square() -> ([Vertex; 4], [u16; 6]) {
        let normal = Vec3::Z;
        let vertices = [
            Vertex { position: Vec3::new(0.0, 0.0, 0.0), normal },
            Vertex { position: Vec3::new(1.0, 0.0, 0.0), normal },
            Vertex { position: Vec3::new(1.0, 1.0, 0.0), normal },
            Vertex { position: Vec3::new(0.0, 1.0, 0.0), normal },
        ];
        (vertices, [0, 1, 2, 0, 2, 3])
    }

    #[test]
    fn indices_are_valid_checks_bounds() {
        let (vertices, indices) = unit_square();
        assert!(indices_are_valid(&indices, vertices.len()));
        assert!(!indices_are_valid(&[4], vertices.len()));
        assert!(!indices_are_valid(&[0, 1, 2, 0, 2, 7], vertices.len()));
    }

    #[test]
    fn triangles_have_area_rejects_degenerate() {
        let (vertices, indices) = unit_square();
        assert!(triangles_have_area(&vertices, &indices));
        // Повторяющаяся вершина даёт нулевую площадь.
        assert!(!triangles_have_area(&vertices, &[0, 1, 1]));
    }

    #[test]
    fn axes_have_distinct_colors_and_expected_directions() {
        let lift = 0.5;
        let axes = axes_lines(lift);
        assert_eq!(axes.len(), 6);
        let pairs = [
            (0, 1, AXIS_X_COLOR, Vec3::X),
            (2, 3, AXIS_Y_COLOR, Vec3::Y),
            (4, 5, AXIS_Z_COLOR, Vec3::Z),
        ];
        for (start, end, color, axis) in pairs {
            assert_eq!(axes[start].color, color.extend(1.0).to_array());
            assert_eq!(axes[end].color, color.extend(1.0).to_array());
            assert_eq!(Vec3::from_array(axes[start].position), Vec3::new(0.0, 0.0, lift));
            let delta = Vec3::from_array(axes[end].position)
                - Vec3::from_array(axes[start].position);
            assert!((delta - axis * AXIS_LENGTH).length() < 1e-6);
        }
    }

    #[test]
    fn marker_is_centered_cross_with_expected_extent() {
        let center = Vec3::new(1.5, -2.5, 0.75);
        let marker = marker_lines(center);
        let midpoint = |a: LineVertex, b: LineVertex| {
            (Vec3::from_array(a.position) + Vec3::from_array(b.position)) * 0.5
        };
        for pair in marker.as_chunks::<2>().0 {
            assert_eq!(midpoint(pair[0], pair[1]), center);
            assert!(
                (Vec3::from_array(pair[0].position) - Vec3::from_array(pair[1].position))
                    .length()
                    > MARKER_HALF_SIZE
            );
            assert_eq!(pair[0].color, pair[1].color);
            assert_eq!(pair[0].color[3], 1.0);
        }
    }
}
