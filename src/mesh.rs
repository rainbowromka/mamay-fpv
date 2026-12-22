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
}
