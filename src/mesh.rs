/// Геометрия тестового куба.
///
/// Куб со стороной 2 м, центр в начале координат `(0, 0, 0)`.
/// Используются нормали граней: у всех вершин одной грани нормаль одинаковая,
/// что даёт плоскую (Low-Poly) заливку при простом диффузном освещении.
use glam::Vec3;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
}

pub const CUBE_SIDE: f32 = 2.0;

const HALF: f32 = CUBE_SIDE / 2.0;

pub const CUBE_VERTICES: [Vertex; 24] = [
    // Грань +X.
    Vertex { position: Vec3::new( HALF, -HALF, -HALF), normal: Vec3::X },
    Vertex { position: Vec3::new( HALF,  HALF, -HALF), normal: Vec3::X },
    Vertex { position: Vec3::new( HALF,  HALF,  HALF), normal: Vec3::X },
    Vertex { position: Vec3::new( HALF, -HALF,  HALF), normal: Vec3::X },
    // Грань -X.
    Vertex { position: Vec3::new(-HALF, -HALF,  HALF), normal: Vec3::NEG_X },
    Vertex { position: Vec3::new(-HALF,  HALF,  HALF), normal: Vec3::NEG_X },
    Vertex { position: Vec3::new(-HALF,  HALF, -HALF), normal: Vec3::NEG_X },
    Vertex { position: Vec3::new(-HALF, -HALF, -HALF), normal: Vec3::NEG_X },
    // Грань +Y.
    Vertex { position: Vec3::new(-HALF,  HALF, -HALF), normal: Vec3::Y },
    Vertex { position: Vec3::new(-HALF,  HALF,  HALF), normal: Vec3::Y },
    Vertex { position: Vec3::new( HALF,  HALF,  HALF), normal: Vec3::Y },
    Vertex { position: Vec3::new( HALF,  HALF, -HALF), normal: Vec3::Y },
    // Грань -Y.
    Vertex { position: Vec3::new( HALF, -HALF, -HALF), normal: Vec3::NEG_Y },
    Vertex { position: Vec3::new( HALF, -HALF,  HALF), normal: Vec3::NEG_Y },
    Vertex { position: Vec3::new(-HALF, -HALF,  HALF), normal: Vec3::NEG_Y },
    Vertex { position: Vec3::new(-HALF, -HALF, -HALF), normal: Vec3::NEG_Y },
    // Грань +Z (верх).
    Vertex { position: Vec3::new(-HALF, -HALF,  HALF), normal: Vec3::Z },
    Vertex { position: Vec3::new( HALF, -HALF,  HALF), normal: Vec3::Z },
    Vertex { position: Vec3::new( HALF,  HALF,  HALF), normal: Vec3::Z },
    Vertex { position: Vec3::new(-HALF,  HALF,  HALF), normal: Vec3::Z },
    // Грань -Z (низ).
    Vertex { position: Vec3::new( HALF, -HALF, -HALF), normal: Vec3::NEG_Z },
    Vertex { position: Vec3::new(-HALF, -HALF, -HALF), normal: Vec3::NEG_Z },
    Vertex { position: Vec3::new(-HALF,  HALF, -HALF), normal: Vec3::NEG_Z },
    Vertex { position: Vec3::new( HALF,  HALF, -HALF), normal: Vec3::NEG_Z },
];

pub const CUBE_INDICES: [u16; 36] = [
     0,  1,  2,  0,  2,  3, // +X
     4,  5,  6,  4,  6,  7, // -X
     8,  9, 10,  8, 10, 11, // +Y
    12, 13, 14, 12, 14, 15, // -Y
    16, 17, 18, 16, 18, 19, // +Z
    20, 21, 22, 20, 22, 23, // -Z
];

/// Границы тестового куба в виде (min, max) для пересечений и выделения.
pub fn cube_bounds() -> (Vec3, Vec3) {
    let half = Vec3::splat(CUBE_SIDE / 2.0);
    (-half, half)
}

/// Вершина разомкнутой линии: позиция и цвет (без освещения).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub position: Vec3,
    pub color: Vec3,
}

impl LineVertex {
    pub const fn new(position: Vec3, color: Vec3) -> Self {
        Self { position, color }
    }
}

/// Половина стороны диагностической сетки в метрах (сетка −10…10 м).
pub const GRID_EXTENT: f32 = 10.0;
/// Шаг мелкой сетки в метрах.
pub const GRID_MINOR_STEP: f32 = 1.0;
/// Шаг основных (более ярких) линий сетки в метрах.
pub const GRID_MAJOR_STEP: f32 = 5.0;
/// Длина цветных осей координат в метрах.
pub const AXIS_LENGTH: f32 = 3.0;
/// Половина размера диагностического маркера точки попадания луча.
pub const MARKER_HALF_SIZE: f32 = 0.15;

const GRID_MINOR_Z: f32 = 0.0;
const GRID_MAJOR_Z: f32 = 0.001;
const AXIS_Z: f32 = 0.002;

const GRID_MINOR_COLOR: Vec3 = Vec3::new(0.32, 0.33, 0.37);
const GRID_MAJOR_COLOR: Vec3 = Vec3::new(0.52, 0.53, 0.58);
pub const AXIS_X_COLOR: Vec3 = Vec3::new(0.90, 0.25, 0.25);
pub const AXIS_Y_COLOR: Vec3 = Vec3::new(0.30, 0.85, 0.30);
pub const AXIS_Z_COLOR: Vec3 = Vec3::new(0.35, 0.50, 0.95);
const MARKER_COLOR: Vec3 = Vec3::new(1.0, 0.85, 0.15);

/// Число вершин диагностической сетки: линии вдоль X и Y через каждый шаг.
pub const GRID_VERTEX_COUNT: usize = {
    let lines_per_direction = (2.0 * GRID_EXTENT / GRID_MINOR_STEP) as usize + 1;
    2 * lines_per_direction * 2
};

/// Горизонтальная сетка XY: мелкие линии через 1 м, основные через 5 м ярче.
pub fn grid_lines() -> Vec<LineVertex> {
    let mut vertices = Vec::with_capacity(GRID_VERTEX_COUNT);
    let lines_per_direction = (2.0 * GRID_EXTENT / GRID_MINOR_STEP) as i32 + 1;

    for index in 0..lines_per_direction {
        let offset = -GRID_EXTENT + f32::from(index as i16) * GRID_MINOR_STEP;
        let major = index % (GRID_MAJOR_STEP / GRID_MINOR_STEP) as i32 == 0;
        let (z, color) = if major {
            (GRID_MAJOR_Z, GRID_MAJOR_COLOR)
        } else {
            (GRID_MINOR_Z, GRID_MINOR_COLOR)
        };
        // Линия вдоль X на фиксированной Y.
        vertices.push(LineVertex::new(Vec3::new(-GRID_EXTENT, offset, z), color));
        vertices.push(LineVertex::new(Vec3::new(GRID_EXTENT, offset, z), color));
        // Линия вдоль Y на фиксированной X.
        vertices.push(LineVertex::new(Vec3::new(offset, -GRID_EXTENT, z), color));
        vertices.push(LineVertex::new(Vec3::new(offset, GRID_EXTENT, z), color));
    }
    vertices
}

/// Цветные полуоси координат: +X — красная, +Y — зелёная, +Z — синяя.
pub fn axes_lines() -> [LineVertex; 6] {
    let origin = Vec3::new(0.0, 0.0, AXIS_Z);
    [
        LineVertex::new(origin, AXIS_X_COLOR),
        LineVertex::new(Vec3::new(AXIS_LENGTH, 0.0, AXIS_Z), AXIS_X_COLOR),
        LineVertex::new(origin, AXIS_Y_COLOR),
        LineVertex::new(Vec3::new(0.0, AXIS_LENGTH, AXIS_Z), AXIS_Y_COLOR),
        LineVertex::new(origin, AXIS_Z_COLOR),
        LineVertex::new(Vec3::new(0.0, 0.0, AXIS_Z + AXIS_LENGTH), AXIS_Z_COLOR),
    ]
}

/// Диагностический крест-маркер в точке попадания луча указателя.
pub fn marker_lines(center: Vec3) -> [LineVertex; 6] {
    let half = Vec3::splat(MARKER_HALF_SIZE);
    [
        LineVertex::new(center - Vec3::new(half.x, 0.0, 0.0), MARKER_COLOR),
        LineVertex::new(center + Vec3::new(half.x, 0.0, 0.0), MARKER_COLOR),
        LineVertex::new(center - Vec3::new(0.0, half.y, 0.0), MARKER_COLOR),
        LineVertex::new(center + Vec3::new(0.0, half.y, 0.0), MARKER_COLOR),
        LineVertex::new(center - Vec3::new(0.0, 0.0, half.z), MARKER_COLOR),
        LineVertex::new(center + Vec3::new(0.0, 0.0, half.z), MARKER_COLOR),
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

    #[test]
    fn cube_has_expected_vertex_and_index_counts() {
        assert_eq!(CUBE_VERTICES.len(), 24);
        assert_eq!(CUBE_INDICES.len(), 36);
    }

    #[test]
    fn all_indices_point_to_existing_vertices() {
        assert!(indices_are_valid(&CUBE_INDICES, CUBE_VERTICES.len()));
        assert!(!indices_are_valid(&[24], CUBE_VERTICES.len()));
    }

    #[test]
    fn all_triangles_have_nonzero_area() {
        assert!(triangles_have_area(&CUBE_VERTICES, &CUBE_INDICES));
    }

    #[test]
    fn normals_are_unit_and_axis_aligned() {
        for vertex in &CUBE_VERTICES {
            let normal = vertex.normal;
            assert!((normal.length() - 1.0).abs() < 1e-6, "нормаль не единичная: {normal:?}");
            let axis_components = [normal.x.abs(), normal.y.abs(), normal.z.abs()];
            assert!(
                axis_components.iter().any(|&component| (component - 1.0).abs() < 1e-6),
                "нормаль не по оси: {normal:?}"
            );
        }
    }

    #[test]
    fn every_face_has_single_normal() {
        for face in CUBE_INDICES.as_chunks::<6>().0 {
            let normals: Vec<Vec3> = face.iter().map(|&i| CUBE_VERTICES[usize::from(i)].normal).collect();
            assert!(
                normals.windows(2).all(|pair| pair[0] == pair[1]),
                "грань содержит разные нормали: {normals:?}"
            );
        }
    }

    #[test]
    fn vertices_of_each_face_are_coplanar() {
        for face in CUBE_INDICES.as_chunks::<6>().0 {
            let points: Vec<Vec3> = face.iter().map(|&i| CUBE_VERTICES[usize::from(i)].position).collect();
            let normal = CUBE_VERTICES[usize::from(face[0])].normal;
            let plane_point = points[0];
            assert!(
                points.iter().all(|point| ((point - plane_point).dot(normal)).abs() < 1e-6),
                "вершины грани не лежат в одной плоскости: {points:?}"
            );
        }
    }

    #[test]
    fn normals_point_outward_from_cube_center() {
        for vertex in &CUBE_VERTICES {
            assert!(
                vertex.normal.dot(vertex.position) > 0.0,
                "нормаль направлена внутрь: {:?}",
                vertex.normal
            );
        }
    }

    #[test]
    fn cube_side_length_is_two_meters() {
        for vertex in &CUBE_VERTICES {
            for axis in [vertex.position.x, vertex.position.y, vertex.position.z] {
                assert!((axis.abs() - HALF).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn cube_bounds_are_symmetric_half_extents() {
        let (min, max) = cube_bounds();
        assert_eq!(min, Vec3::splat(-HALF));
        assert_eq!(max, Vec3::splat(HALF));
    }

    #[test]
    fn grid_has_expected_vertex_count_and_lies_on_xy_plane() {
        let grid = grid_lines();
        assert_eq!(grid.len(), GRID_VERTEX_COUNT);
        assert_eq!(grid.len() % 2, 0, "каждая линия должна состоять из двух вершин");
        for vertex in &grid {
            assert!(vertex.position.z == GRID_MINOR_Z || vertex.position.z == GRID_MAJOR_Z);
            assert!(vertex.position.x.abs() <= GRID_EXTENT + 1e-6);
            assert!(vertex.position.y.abs() <= GRID_EXTENT + 1e-6);
            for channel in [vertex.color.x, vertex.color.y, vertex.color.z] {
                assert!((0.0..=1.0).contains(&channel));
            }
        }
    }

    #[test]
    fn grid_major_lines_are_brighter_and_raised() {
        let grid = grid_lines();
        let major: Vec<&LineVertex> = grid.iter().filter(|v| v.position.z == GRID_MAJOR_Z).collect();
        let minor: Vec<&LineVertex> = grid.iter().filter(|v| v.position.z == GRID_MINOR_Z).collect();
        assert!(major.len() >= 8, "основных линий должно быть не меньше восьми: {}", major.len());
        assert!(minor.len() > major.len());
        let major_luminance = major[0].color.x + major[0].color.y + major[0].color.z;
        let minor_luminance = minor[0].color.x + minor[0].color.y + minor[0].color.z;
        assert!(major_luminance > minor_luminance);
        // Основные линии идут через каждые 5 м: их координаты кратны шагу.
        for vertex in &major {
            assert!(
                (vertex.position.x.rem_euclid(GRID_MAJOR_STEP) < 1e-6
                    && vertex.position.y.abs() <= GRID_EXTENT)
                    || (vertex.position.y.rem_euclid(GRID_MAJOR_STEP) < 1e-6
                        && vertex.position.x.abs() <= GRID_EXTENT)
            );
        }
    }

    #[test]
    fn axes_have_distinct_colors_and_expected_directions() {
        let axes = axes_lines();
        assert_eq!(axes.len(), 6);
        let pairs = [(0, 1, AXIS_X_COLOR, Vec3::X), (2, 3, AXIS_Y_COLOR, Vec3::Y), (4, 5, AXIS_Z_COLOR, Vec3::Z)];
        for (start, end, color, axis) in pairs {
            assert_eq!(axes[start].color, color);
            assert_eq!(axes[end].color, color);
            assert_eq!(axes[start].position, Vec3::new(0.0, 0.0, AXIS_Z));
            let delta = axes[end].position - axes[start].position;
            assert!((delta - axis * AXIS_LENGTH).length() < 1e-6);
        }
    }

    #[test]
    fn marker_is_centered_cross_with_expected_extent() {
        let center = Vec3::new(1.5, -2.5, 0.75);
        let marker = marker_lines(center);
        let midpoint = |a: LineVertex, b: LineVertex| (a.position + b.position) * 0.5;
        for pair in marker.as_chunks::<2>().0 {
            assert_eq!(midpoint(pair[0], pair[1]), center);
            assert!((pair[0].position - pair[1].position).length() > MARKER_HALF_SIZE);
            assert_eq!(pair[0].color, pair[1].color);
        }
    }
}
