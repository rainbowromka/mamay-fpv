/// Геометрические примитивы и проверки геометрии.
///
/// XY — плоскость карты, Z — вертикальная ось вверх.
use glam::{Vec3, Vec4};

/// Освещаемая вершина треугольника: позиция и нормаль.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
}

/// Вершина разомкнутой линии: позиция и цвет RGBA (альфа задаёт
/// прозрачность; смешивание включено в пайплайне линий). Поля — массивы,
/// чтобы структура не содержала выравнивающего паддинга (требование Pod).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

impl LineVertex {
    pub fn new(position: Vec3, color: Vec4) -> Self {
        Self { position: position.to_array(), color: color.to_array() }
    }
}

/// Вершина текстурированного квада растрового слоя: позиция, текстурные
/// координаты и цвет RGBA (альфа — непрозрачность слоя). Поля — массивы,
/// чтобы структура не содержала выравнивающего паддинга (требование Pod).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RasterVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl RasterVertex {
    pub fn new(position: Vec3, uv: (f32, f32), color: Vec4) -> Self {
        Self { position: position.to_array(), uv: [uv.0, uv.1], color: color.to_array() }
    }
}

/// Индексы квада растрового слоя: два треугольника по четырём углам.
pub const RASTER_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

/// Цвет рамки выделенного растрового слоя — красный.
pub const SELECTION_COLOR: Vec3 = Vec3::new(1.0, 0.08, 0.08);

/// Вершины горизонтального квада слоя по четырём (возможно, повёрнутым) углам
/// `corners` на высоте `z`. Порядок углов — как у `RasterLayer::quad_corners`:
/// низ-лево, низ-право, верх-право, верх-лево в локальных осях изображения.
/// Изображение читается построчно сверху вниз, поэтому UV жёстко привязаны
/// к углам: при повороте картинка поворачивается вместе с геометрией.
pub fn raster_quad_vertices(corners: [Vec3; 4], z: f32, opacity: f32) -> [RasterVertex; 4] {
    let color = Vec4::new(1.0, 1.0, 1.0, opacity.clamp(0.0, 1.0));
    [
        RasterVertex::new(Vec3::new(corners[0].x, corners[0].y, z), (0.0, 1.0), color),
        RasterVertex::new(Vec3::new(corners[1].x, corners[1].y, z), (1.0, 1.0), color),
        RasterVertex::new(Vec3::new(corners[2].x, corners[2].y, z), (1.0, 0.0), color),
        RasterVertex::new(Vec3::new(corners[3].x, corners[3].y, z), (0.0, 0.0), color),
    ]
}

/// Замкнутая рамка по четырём углам слоя на высоте `z`: подсветка выбранного
/// растрового слоя (четыре сегмента по два конца).
pub fn selection_outline(corners: [Vec3; 4], z: f32) -> [LineVertex; 8] {
    let color = SELECTION_COLOR.extend(1.0);
    let corners = corners.map(|corner| Vec3::new(corner.x, corner.y, z));
    let mut lines = [LineVertex::new(Vec3::ZERO, color); 8];
    for index in 0..4 {
        lines[index * 2] = LineVertex::new(corners[index], color);
        lines[index * 2 + 1] = LineVertex::new(corners[(index + 1) % 4], color);
    }
    lines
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
    fn raster_quad_maps_image_top_to_far_side() {
        let bounds = crate::scene::Rect::new(-100.0, -50.0, 100.0, 50.0);
        let corners = [
            Vec3::new(bounds.min_x, bounds.min_y, 0.0),
            Vec3::new(bounds.max_x, bounds.min_y, 0.0),
            Vec3::new(bounds.max_x, bounds.max_y, 0.0),
            Vec3::new(bounds.min_x, bounds.max_y, 0.0),
        ];
        let quad = raster_quad_vertices(corners, 0.0, 0.8);
        assert_eq!(quad.len(), 4);
        assert!(indices_are_valid(&RASTER_INDICES, quad.len()));
        // Углы квада совпадают с переданными углами, Z строго 0.
        for (vertex, corner) in quad.iter().zip(corners) {
            assert_eq!(Vec3::from_array(vertex.position), corner);
            assert_eq!(vertex.position[2], 0.0);
        }
        // Верх изображения (v = 0) — у дальней стороны max_y, низ (v = 1) — у min_y.
        assert_eq!(quad[0].uv, [0.0, 1.0]);
        assert_eq!(quad[1].uv, [1.0, 1.0]);
        assert_eq!(quad[2].uv, [1.0, 0.0]);
        assert_eq!(quad[3].uv, [0.0, 0.0]);
        // Альфа-компонент равен непрозрачности слоя, RGB не искажены.
        for vertex in quad {
            assert_eq!(vertex.color[3], 0.8);
            assert_eq!(&vertex.color[0..3], &[1.0, 1.0, 1.0]);
        }
        // Обводка: нормаль +Z, обход против часовой смотря сверху (не отсекается).
        let area_check = triangles_have_area(
            &[
                Vertex { position: Vec3::from_array(quad[0].position), normal: Vec3::Z },
                Vertex { position: Vec3::from_array(quad[1].position), normal: Vec3::Z },
                Vertex { position: Vec3::from_array(quad[2].position), normal: Vec3::Z },
                Vertex { position: Vec3::from_array(quad[3].position), normal: Vec3::Z },
            ],
            &RASTER_INDICES,
        );
        assert!(area_check);
    }

    #[test]
    fn raster_quad_uv_stay_attached_to_rotated_corners() {
        use std::f32::consts::FRAC_PI_2;
        let mut layer = crate::scene::RasterLayer::new(
            "п".to_owned(),
            std::path::Path::new("a.png").to_path_buf(),
            100,
            50,
        );
        layer.rotation = FRAC_PI_2;
        layer.translate(300.0, -200.0);
        let quad = raster_quad_vertices(layer.quad_corners(), 0.0, 1.0);
        for (vertex, corner) in quad.iter().zip(layer.quad_corners()) {
            assert!((Vec3::from_array(vertex.position) - corner).length() < 1e-4);
        }
        assert_eq!(quad[0].uv, [0.0, 1.0]);
        assert_eq!(quad[2].uv, [1.0, 0.0]);
        // Площадь треугольников ненулевая и обход остаётся против часовой (+Z).
        let vertices: Vec<Vertex> = quad
            .iter()
            .map(|v| Vertex { position: Vec3::from_array(v.position), normal: Vec3::Z })
            .collect();
        assert!(triangles_have_area(&vertices, &RASTER_INDICES));
        let normal = (vertices[1].position - vertices[0].position)
            .cross(vertices[2].position - vertices[0].position);
        assert!(normal.z > 0.0, "квад вывернулся при повороте: {normal:?}");
    }

    #[test]
    fn selection_outline_is_closed_red_loop_over_corners() {
        let corners = [
            Vec3::new(-10.0, -20.0, 0.0),
            Vec3::new(30.0, -20.0, 0.0),
            Vec3::new(30.0, 40.0, 0.0),
            Vec3::new(-10.0, 40.0, 0.0),
        ];
        let outline = selection_outline(corners, 0.0);
        assert_eq!(outline.len(), 8);
        for pair in outline.as_chunks::<2>().0 {
            assert_eq!(pair[0].color, pair[1].color);
            assert_eq!(pair[0].color[3], 1.0);
            // Рамка красная: R заметно выше G и B.
            assert!(pair[0].color[0] > 0.9 && pair[0].color[1] < 0.2 && pair[0].color[2] < 0.2);
        }
        for index in 0..4 {
            let end = Vec3::from_array(outline[index * 2 + 1].position);
            let next = Vec3::from_array(outline[(index * 2 + 2) % 8].position);
            assert_eq!(end, next, "рамка не замкнута в сегменте {index}");
        }
        for vertex in outline {
            assert_eq!(vertex.position[2], 0.0);
            assert!(
                (vertex.position[0] == -10.0 || vertex.position[0] == 30.0)
                    || (vertex.position[1] == -20.0 || vertex.position[1] == 40.0)
            );
        }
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
